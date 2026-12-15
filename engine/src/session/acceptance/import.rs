//! Acceptance criteria read from specification documents a repository already keeps: Markdown
//! specifications with requirements and scenarios, change folders that add, modify, remove or
//! rename requirements of a base specification, and Gherkin feature files. Every criterion
//! keeps its original text, file and line; what the documents do not support or contradict is
//! listed for review instead of entering the contract. Reads and writes no files.
use super::{SOURCE_KINDS, contract_digest, validate_contract};
use crate::values::line_text;
use serde_json::{Value, json};

mod gherkin;
mod markdown;

/// The most criteria one contract holds, as for an issue; later ones are counted, not kept.
pub const MAX: usize = 32;
/// The longest criterion text a contract holds, in UTF-16 units.
pub const LENGTH: usize = 512;
/// The source kind every imported criterion cites.
pub const KIND: &str = "specification";
/// The check every imported criterion names.
pub const CHECK: &str = "specification-check";
/// The prefix of a decision a clarification marker in a document opens.
pub const CLARIFY: &str = "clarify:";
const CONTRACT_BYTES: usize = 32 * 1024;

/// One document as the caller read it: its root-relative path, text and content identity.
#[derive(Debug, Clone)]
pub struct Document {
    pub path: String,
    pub text: String,
    pub identity: String,
}

/// A change document and the base specification its path convention names; `base` is `None`
/// when that file does not exist.
#[derive(Debug, Clone)]
pub struct Change {
    pub document: Document,
    pub base_path: String,
    pub base: Option<Document>,
}

/// What to import: standalone documents, change documents paired with their base, an optional
/// earlier contract to compare against and carry decisions from, the intent and the time the
/// documents were read.
pub struct Request<'a> {
    pub documents: Vec<Document>,
    pub changes: Vec<Change>,
    pub previous: Option<&'a Value>,
    pub intent: Option<&'a str>,
    pub observed_at: &'a str,
}

/// A criterion as one document states it, before it is given a contract-wide ID.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stated {
    /// The ID within its document: a literal requirement ID or a slug of its names.
    pub id: String,
    /// The requirement a scenario belongs to, by name, for pairing a change with its base.
    pub group: Option<String>,
    pub text: String,
    /// Shorter text naming the criterion, used when `text` is too long for a contract.
    pub heading: String,
    pub line: usize,
}

/// What a change document does to one requirement of its base.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Operation {
    Added,
    Modified,
    Removed,
    Renamed(String),
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Parsed {
    pub criteria: Vec<Stated>,
    /// The line and text of each clarification marker.
    pub clarifications: Vec<(usize, String)>,
    /// The line and reason of each statement the reader could not take as a criterion.
    pub review: Vec<(usize, String)>,
    /// Requirement name, operation and line of each change section entry.
    pub operations: Vec<(String, Operation, usize)>,
    /// The document has change sections at all.
    pub delta: bool,
}

fn parse(document: &Document) -> Parsed {
    if document.path.ends_with(".feature") {
        gherkin::parse(&document.text)
    } else {
        markdown::parse(&document.text)
    }
}

/// Lowercase letters and digits of any script joined by single hyphens, at most 64
/// characters, so a name keeps its ID wherever it moves in the document.
pub(crate) fn slug(text: &str) -> String {
    let mut slug = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug: String = slug.trim_end_matches('-').chars().take(64).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// The name a document's criteria IDs start with: the folder of a `spec.md`, otherwise the
/// file name without its extension.
fn document_name(path: &str) -> String {
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let name = if stem.eq_ignore_ascii_case("spec") {
        parts.next().unwrap_or(stem)
    } else {
        stem
    };
    match slug(name) {
        slug if slug.is_empty() => "spec".into(),
        slug => slug,
    }
}

/// A criterion with its contract-wide ID and where it came from.
#[derive(Debug, Clone)]
struct Entry {
    id: String,
    group: Option<String>,
    text: String,
    heading: String,
    path: String,
    line: usize,
    identity: String,
    /// `accepted` from a specification, `proposed` from a change.
    status: &'static str,
    /// `added`, `modified` or `renamed` when a change made it what it is.
    change: Option<&'static str>,
}

fn entries(document: &Document, parsed: &Parsed, status: &'static str) -> Vec<Entry> {
    let name = document_name(&document.path);
    parsed
        .criteria
        .iter()
        .map(|stated| Entry {
            id: format!("{name}/{}", stated.id),
            group: stated.group.clone(),
            text: stated.text.clone(),
            heading: stated.heading.clone(),
            path: document.path.clone(),
            line: stated.line,
            identity: document.identity.clone(),
            status,
            change: None,
        })
        .collect()
}

struct Review(Vec<Value>);

impl Review {
    fn add(&mut self, path: &str, line: usize, reason: impl Into<String>) {
        self.0
            .push(json!({"path": path, "line": line, "reason": reason.into()}));
    }
}

fn same_group(entry: &Entry, name: &str) -> bool {
    entry
        .group
        .as_deref()
        .is_some_and(|group| group.trim().eq_ignore_ascii_case(name.trim()))
}

/// The base's criteria with the change applied: renames, removals and modifications in place,
/// additions at the end. Removed criteria go to `history`; an operation the base does not
/// support is listed for review and changes nothing.
fn paired(
    change: &Change,
    review: &mut Review,
    history: &mut Vec<Value>,
    clarifications: &mut Vec<(String, usize, String)>,
) -> Vec<Entry> {
    let base_parsed = change.base.as_ref().map(parse).unwrap_or_default();
    let mut base: Vec<Entry> = change
        .base
        .as_ref()
        .map(|document| entries(document, &base_parsed, "accepted"))
        .unwrap_or_default();
    if let Some(document) = &change.base {
        for (line, reason) in &base_parsed.review {
            review.add(&document.path, *line, reason);
        }
        for (line, text) in &base_parsed.clarifications {
            clarifications.push((document.path.clone(), *line, text.clone()));
        }
    }
    let document = &change.document;
    let parsed = parse(document);
    for (line, reason) in &parsed.review {
        review.add(&document.path, *line, reason);
    }
    for (line, text) in &parsed.clarifications {
        clarifications.push((document.path.clone(), *line, text.clone()));
    }
    if !parsed.delta {
        review.add(
            &document.path,
            1,
            "states no ADDED, MODIFIED, REMOVED or RENAMED requirements section",
        );
        return base;
    }
    let missing = |review: &mut Review, line: usize, what: &str, name: &str| {
        let reason = match &change.base {
            Some(_) => format!(
                "{what} requirement \"{name}\", which {} does not state",
                change.base_path
            ),
            None => format!(
                "{what} requirement \"{name}\", but {} does not exist",
                change.base_path
            ),
        };
        review.add(&document.path, line, reason);
    };
    // The change's own criteria, as IDs of the base it changes.
    let name = document_name(&change.base_path);
    let proposed = |group: &str, change_kind: &'static str| -> Vec<Entry> {
        parsed
            .criteria
            .iter()
            .filter(|stated| {
                stated
                    .group
                    .as_deref()
                    .is_some_and(|g| g.trim().eq_ignore_ascii_case(group.trim()))
            })
            .map(|stated| Entry {
                id: format!("{name}/{}", stated.id),
                group: stated.group.clone(),
                text: stated.text.clone(),
                heading: stated.heading.clone(),
                path: document.path.clone(),
                line: stated.line,
                identity: document.identity.clone(),
                status: "proposed",
                change: Some(change_kind),
            })
            .collect()
    };
    let mut added = Vec::new();
    for (group, operation, line) in &parsed.operations {
        let present = base.iter().any(|entry| same_group(entry, group));
        match operation {
            Operation::Renamed(to) => {
                if !present {
                    missing(review, *line, "renames", group);
                    continue;
                }
                let (from, to_slug) = (slug(group), slug(to));
                for entry in base.iter_mut().filter(|entry| same_group(entry, group)) {
                    let old = entry.id.clone();
                    if let Some(rest) = entry.id.strip_prefix(&format!("{name}/{from}")) {
                        entry.id = format!("{name}/{to_slug}{rest}");
                    }
                    entry.group = Some(to.clone());
                    entry.change = Some("renamed");
                    history.push(json!({
                        "id": old, "description": entry.text, "path": entry.path,
                        "line": entry.line,
                        "reason": format!("renamed to {} by {}:{line}", entry.id, document.path),
                    }));
                }
            }
            Operation::Removed => {
                if !present {
                    missing(review, *line, "removes", group);
                    continue;
                }
                base.retain(|entry| {
                    if same_group(entry, group) {
                        history.push(json!({
                            "id": entry.id, "description": entry.text, "path": entry.path,
                            "line": entry.line,
                            "reason": format!("removed by {}:{line}", document.path),
                        }));
                        false
                    } else {
                        true
                    }
                });
            }
            Operation::Modified => {
                if !present {
                    missing(review, *line, "modifies", group);
                    continue;
                }
                // A criterion the change restates unchanged stays the base's.
                let replacement: Vec<Entry> = proposed(group, "modified")
                    .into_iter()
                    .map(|proposed| {
                        base.iter()
                            .find(|entry| entry.id == proposed.id && entry.text == proposed.text)
                            .cloned()
                            .unwrap_or(proposed)
                    })
                    .collect();
                let at = base
                    .iter()
                    .position(|entry| same_group(entry, group))
                    .expect("present");
                for entry in base.iter().filter(|entry| same_group(entry, group)) {
                    if !replacement
                        .iter()
                        .any(|r| r.id == entry.id && r.text == entry.text)
                    {
                        history.push(json!({
                            "id": entry.id, "description": entry.text, "path": entry.path,
                            "line": entry.line,
                            "reason": format!("superseded by {}:{line}", document.path),
                        }));
                    }
                }
                base.retain(|entry| !same_group(entry, group));
                base.splice(at..at, replacement);
            }
            Operation::Added => {
                if present {
                    review.add(
                        &document.path,
                        *line,
                        format!(
                            "adds requirement \"{group}\", which {} already states; the base is kept",
                            change.base_path
                        ),
                    );
                    continue;
                }
                added.extend(proposed(group, "added"));
            }
        }
    }
    // A change criterion in no operation's requirement is not part of any change section.
    for stated in &parsed.criteria {
        let covered = parsed.operations.iter().any(|(group, operation, _)| {
            matches!(operation, Operation::Added | Operation::Modified)
                && stated
                    .group
                    .as_deref()
                    .is_some_and(|g| g.trim().eq_ignore_ascii_case(group.trim()))
        });
        if !covered {
            review.add(
                &document.path,
                stated.line,
                "states a criterion outside an ADDED or MODIFIED requirement",
            );
        }
    }
    base.extend(added);
    base
}

/// The import of `request`: a draft contract (`null` when no criterion was found), where each
/// criterion came from, criteria a change removed or superseded, statements to review, and how
/// the contract differs from a previous one.
pub fn import(request: &Request) -> Result<Value, String> {
    if let Some(previous) = request.previous {
        validate_contract(previous)?;
    }
    let mut review = Review(Vec::new());
    let mut history = Vec::new();
    let mut clarifications: Vec<(String, usize, String)> = Vec::new();
    let mut all: Vec<Entry> = Vec::new();
    let bases: Vec<&str> = request
        .changes
        .iter()
        .map(|change| change.base_path.as_str())
        .collect();
    for document in &request.documents {
        // A base a change is paired with is read with the change.
        if bases.contains(&document.path.as_str()) {
            continue;
        }
        let parsed = parse(document);
        for (line, reason) in &parsed.review {
            review.add(&document.path, *line, reason);
        }
        for (line, text) in &parsed.clarifications {
            clarifications.push((document.path.clone(), *line, text.clone()));
        }
        if parsed.delta {
            review.add(
                &document.path,
                1,
                "is a change document; name its folder as a change to pair it with its base",
            );
            continue;
        }
        if parsed.criteria.is_empty() && parsed.review.is_empty() {
            review.add(
                &document.path,
                1,
                "states no criterion this reader recognizes",
            );
        }
        all.extend(entries(document, &parsed, "accepted"));
    }
    let mut seen_bases: Vec<&str> = Vec::new();
    for change in &request.changes {
        if seen_bases.contains(&change.base_path.as_str()) {
            review.add(
                &change.document.path,
                1,
                format!(
                    "changes {}, which another change also changes; only the first is applied",
                    change.base_path
                ),
            );
            continue;
        }
        seen_bases.push(&change.base_path);
        all.extend(paired(
            change,
            &mut review,
            &mut history,
            &mut clarifications,
        ));
    }
    // One criterion per ID: a later statement of the same ID is shown once, for review.
    let mut criteria: Vec<Entry> = Vec::new();
    for entry in all {
        if !line_text(description(&entry), LENGTH) || description(&entry).trim().is_empty() {
            review.add(
                &entry.path,
                entry.line,
                format!(
                    "states criterion {} with a name too long or with control characters for a contract",
                    entry.id
                ),
            );
        } else if let Some(first) = criteria.iter().find(|kept| kept.id == entry.id) {
            review.add(
                &entry.path,
                entry.line,
                format!(
                    "states criterion {} again; {}:{} is kept",
                    entry.id, first.path, first.line
                ),
            );
        } else {
            criteria.push(entry);
        }
    }
    let decisions = decisions(&clarifications, request.previous);
    let stated = criteria.len();
    criteria.truncate(MAX);
    let observed = request.observed_at;
    loop {
        let omitted = stated - criteria.len();
        let contract = (!criteria.is_empty()).then(|| {
            built(
                &criteria,
                &decisions.kept,
                decisions.omitted,
                omitted,
                request,
                observed,
            )
        });
        let fits = contract.as_ref().is_none_or(|contract| {
            serde_json::to_vec(contract).is_ok_and(|bytes| bytes.len() <= CONTRACT_BYTES)
        });
        if !fits {
            criteria.pop();
            continue;
        }
        if let Some(contract) = &contract {
            validate_contract(contract)?;
        }
        let mut result = json!({
            "contract": contract,
            "criteria": criteria.iter().enumerate().map(|(index, entry)| {
                let mut value = json!({
                    "id": entry.id, "sourceId": source_id(index), "path": entry.path,
                    "line": entry.line, "status": entry.status, "change": entry.change,
                });
                if description(entry) != entry.text {
                    value["text"] = json!("heading");
                }
                value
            }).collect::<Vec<_>>(),
            "omitted": omitted,
            "history": history,
            "review": review.0,
        });
        if let (Some(previous), Some(contract)) = (request.previous, &contract) {
            result["revision"] = revision(previous, contract)?;
        }
        return Ok(result);
    }
}

fn source_id(index: usize) -> String {
    format!("spec-{}", index + 1)
}

/// The criterion's own text when a contract can hold it, else the heading that names it.
fn description(entry: &Entry) -> &str {
    if line_text(&entry.text, LENGTH) {
        &entry.text
    } else {
        &entry.heading
    }
}

struct Decisions {
    kept: Vec<Value>,
    omitted: usize,
}

/// One blocking decision per clarification marker, then the previous contract's decisions that
/// no marker opens: those stay as they were, resolved or not.
fn decisions(clarifications: &[(String, usize, String)], previous: Option<&Value>) -> Decisions {
    let mut kept: Vec<Value> = Vec::new();
    for (path, line, text) in clarifications {
        let name = match slug(text) {
            name if name.is_empty() => "needs-clarification".to_owned(),
            name => name,
        };
        let base = format!("{CLARIFY}{name}");
        let mut id = base.clone();
        let mut n = 2;
        while kept.iter().any(|d| d["id"] == id.as_str()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let full = format!("{path}:{line}: {text}");
        let description = if line_text(&full, 512) {
            full
        } else {
            format!("{path}:{line}: a clarification the specification marks")
        };
        kept.push(
            json!({"id": id, "description": description, "blocking": true, "resolved": false}),
        );
    }
    if let Some(previous) = previous {
        for decision in previous["decisions"].as_array().into_iter().flatten() {
            let id = decision["id"].as_str().unwrap_or_default();
            if !id.starts_with(CLARIFY) && !kept.iter().any(|d| d["id"] == id) {
                kept.push(decision.clone());
            }
        }
    }
    let omitted = kept.len().saturating_sub(MAX);
    kept.truncate(MAX);
    Decisions { kept, omitted }
}

fn built(
    criteria: &[Entry],
    decisions: &[Value],
    decisions_omitted: usize,
    omitted: usize,
    request: &Request,
    observed: &str,
) -> Value {
    debug_assert!(SOURCE_KINDS.contains(&KIND));
    let scope = json!(["."]);
    let mut questions = Vec::new();
    if omitted > 0 {
        questions.push(format!(
            "{omitted} criteria the specifications state are not in this contract; read them in the specifications"
        ));
    }
    if decisions_omitted > 0 {
        questions.push(format!(
            "{decisions_omitted} clarifications or decisions are not in this contract; read them in the specifications"
        ));
    }
    let mut paths: Vec<&str> = Vec::new();
    for entry in criteria {
        if !paths.contains(&entry.path.as_str()) {
            paths.push(&entry.path);
        }
    }
    let intent = request
        .intent
        .filter(|intent| !intent.trim().is_empty() && line_text(intent, 512))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let named = format!("The acceptance criteria of {}", paths.join(", "));
            if line_text(&named, 512) {
                named
            } else {
                format!(
                    "The acceptance criteria of {} specification documents",
                    paths.len()
                )
            }
        });
    json!({
        "formatVersion": 1,
        "intent": intent,
        "exclusions": [],
        "context": {
            "formatVersion": 1,
            "scope": scope,
            "sources": criteria.iter().enumerate().map(|(index, entry)| json!({
                "id": source_id(index), "kind": KIND,
                "reference": format!("{}:{}", entry.path, entry.line),
                "identity": entry.identity, "observedAt": observed, "scope": scope,
                "provenance": "observed", "status": entry.status,
            })).collect::<Vec<_>>(),
            "constraints": [],
            "checks": [{
                "id": CHECK,
                "description": "Check the behavior the criterion states against its specification",
                "sourceIds": [], "scope": scope,
            }],
            "questions": questions,
            "coverage": if omitted + decisions_omitted > 0 { "incomplete" } else { "unknown" },
        },
        "criteria": criteria.iter().enumerate().map(|(index, entry)| json!({
            "id": entry.id, "description": description(entry), "required": true,
            "scope": scope, "sourceIds": [source_id(index)], "checkIds": [CHECK],
            "evidenceKind": "check",
        })).collect::<Vec<_>>(),
        "decisions": decisions,
        "derivation": {
            "reporter": "craft acceptance-import", "method": "observed", "observedAt": observed,
        },
    })
}

/// How `contract` differs from `previous` by criterion ID. Evidence recorded against the
/// previous contract is stale for a different one.
fn revision(previous: &Value, contract: &Value) -> Result<Value, String> {
    let before = previous["criteria"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let after = contract["criteria"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let find = |list: &[Value], id: &Value| list.iter().find(|c| &c["id"] == id).cloned();
    let mut changes = json!({"added": [], "modified": [], "removed": [], "unchanged": []});
    for criterion in after {
        let key = match find(before, &criterion["id"]) {
            None => "added",
            Some(old) if old["description"] != criterion["description"] => "modified",
            Some(_) => "unchanged",
        };
        changes[key]
            .as_array_mut()
            .unwrap()
            .push(criterion["id"].clone());
    }
    for criterion in before {
        if find(after, &criterion["id"]).is_none() {
            changes["removed"]
                .as_array_mut()
                .unwrap()
                .push(criterion["id"].clone());
        }
    }
    let (from, to) = (contract_digest(previous)?, contract_digest(contract)?);
    changes["previous"] = json!(from);
    changes["evidence"] = json!(if from == to { "current" } else { "stale" });
    Ok(changes)
}

#[cfg(test)]
mod tests;
