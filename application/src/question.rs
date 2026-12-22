//! A structural lookup: refresh Project Intelligence within a short budget, answer from verified
//! evidence for the sources it covers and search the remaining in-scope sources literally, or
//! the whole scope when the index cannot answer and the caller wants that search.
use crate::{failure::Failure, project};
use craft_engine::{
    contracts,
    discovery::question::{self, Coverage, Question},
};
use craft_platform::{
    providers::{ACTIVE, for_path, kinds},
    state,
    store::Query,
};
use serde_json::{Value, json};
use std::path::Path;

/// Extraction time one routed lookup may spend; sources it defers stay pending and are
/// searched literally, and a later lookup continues the refresh.
pub const REFRESH_MS: u64 = 2_000;

/// What a lookup searches literally when the index cannot answer it alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Literal {
    /// The gap sources beside indexed rows, or the whole scope when the index cannot answer.
    Whole,
    /// Only the gap sources beside indexed rows: a caller that delivers indexed answers alone,
    /// such as a hook, would discard a search of the whole scope, and on a large checkout that
    /// search alone outlasts the hook's deadline. The result then has no matches and
    /// `literal: "not-run"`.
    Gaps,
}

/// The lookups of one event. They read the index as the first complete refresh left it, so a
/// callers lookup and the declaration beside it check the project's sources once.
#[derive(Default)]
pub struct Lookups(Option<crate::evidence::Refreshed>);

/// Answer `input` (`ask`, `value`, `paths`, optional `limit` and `after`), refreshing the
/// index for at most `refresh_ms`. `locate` runs a literal search request, as far as `literal`
/// allows. `route.complete` says whether an empty answer is an absence.
pub fn answer(
    root: &Path,
    input: &Value,
    refresh_ms: u64,
    lookups: &mut Lookups,
    literal: Literal,
    locate: impl FnOnce(&Value) -> Result<Value, Failure>,
) -> Result<Value, Failure> {
    let question = question::question(input)?;
    let root = state::canonical_root(root)?;
    let mut coverage = Coverage {
        enabled: contracts::evidence_enabled(&project::configuration(&root)?)?,
        ..Coverage::default()
    };
    let mut answer = None;
    if coverage.enabled {
        match observe(&root, &question, refresh_ms, lookups, &mut coverage) {
            Ok(result) => answer = result,
            // A refresh holding the store longer than a lookup waits, such as the session's
            // background indexing, is not a broken index.
            Err(failure) if failure.busy() => coverage.busy = true,
            Err(failure) => coverage.unavailable = Some(failure.message),
        }
    }
    let mut route = question::route(&question, &coverage);
    let (mut result, searched) = match (route["answeredBy"].as_str(), answer) {
        (Some("intelligence"), Some(answer)) => (answer, true),
        // A continued page carries only further index rows; the first page searched the gaps.
        (Some("intelligence+locate"), Some(answer)) if !question.after.is_empty() => {
            (answer, false)
        }
        (Some("intelligence+locate"), Some(mut answer)) => {
            // A symlinked source is never read, so it is counted as a skipped gap rather than
            // refused as a search scope, which would fail the whole lookup.
            let (gaps, linked): (Vec<_>, Vec<_>) = coverage
                .gaps()
                .into_iter()
                .partition(|path| !craft_platform::search::symlinked(&root, path));
            let mut gaps = if gaps.is_empty() {
                json!({"matches": [], "truncated": false, "skipped": {}})
            } else {
                locate(&question::literal(&question, Some(&gaps)))?
            };
            if !linked.is_empty() {
                let skipped = gaps["skipped"]["symlink"].as_u64().unwrap_or(0);
                gaps["skipped"]["symlink"] = json!(skipped + linked.len() as u64);
            }
            // A skipped gap file (oversized, binary, unreadable) was not searched.
            let complete = gaps["truncated"] == false
                && gaps["skipped"]
                    .as_object()
                    .is_some_and(|skipped| skipped.values().all(|count| count == 0));
            answer["gapSearch"] = gaps;
            (answer, complete)
        }
        _ if literal == Literal::Gaps => (json!({"matches": [], "literal": "not-run"}), false),
        _ => (locate(&question::literal(&question, None))?, false),
    };
    route["complete"] = json!(searched && coverage.excluded_within.is_empty());
    result["route"] = route;
    Ok(result)
}

/// How long a lookup waits for the store while another process refreshes it.
const LOOKUP_WAIT: std::time::Duration = std::time::Duration::from_millis(400);

/// Refresh and record the scope's coverage; when the index can answer, query it and verify the
/// cited sources, leaving out rows from sources that changed since the refresh.
fn observe(
    root: &Path,
    question: &Question,
    refresh_ms: u64,
    lookups: &mut Lookups,
    coverage: &mut Coverage,
) -> Result<Option<Value>, Failure> {
    let database = state::shared(root, "intelligence", true)?.join("project.sqlite");
    let (field, answers) = question.ask.evidence();
    let wanted: Vec<&str> = ACTIVE
        .iter()
        .flat_map(|provider| kinds(provider).iter().copied())
        .filter(|kind| answers(kind))
        .collect();
    let answering: Vec<_> = ACTIVE
        .iter()
        .copied()
        .filter(|provider| kinds(provider).iter().any(|kind| answers(kind)))
        .collect();
    // A source is unindexed for this question when no answering provider reads it, or when the
    // refresh leaves it unread as data (`unread`). A background refresh releases the store
    // between short chunks; the lookup waits for its turn.
    let current = crate::evidence::current_since(
        &mut lookups.0,
        root,
        &database,
        LOOKUP_WAIT,
        refresh_ms,
        &mut |path, unread| {
            if question::within(path, &question.scopes)
                && question.ask.candidate(path)
                && (unread || !for_path(path).is_some_and(|provider| answering.contains(&provider)))
            {
                coverage.unindexed.push(path.to_string());
            }
        },
    )?;
    let (store, refreshed) = (&current.store, &current.refreshed);
    let status = &refreshed["coverage"];
    coverage.inventory_complete = status["inventoryComplete"] == true;
    let exclusions: Vec<String> = serde_json::from_value(status["exclusions"].clone())
        .map_err(|_| "invalid stored evidence exclusions")?;
    coverage.excluded = question
        .scopes
        .iter()
        .filter(|scope| contracts::excluded(scope, &exclusions))
        .cloned()
        .collect();
    coverage.excluded_within = exclusions
        .into_iter()
        .filter(|exclusion| question::within(exclusion, &question.scopes))
        .collect();
    for (path, provider, outcome) in store.unextracted()? {
        if answering.contains(&provider.as_str()) && question::within(&path, &question.scopes) {
            match outcome.as_str() {
                "failed" => coverage.failed.push(path),
                "partial" => coverage.partial.push(path),
                _ => coverage.pending.push(path),
            }
        }
    }
    // Past the gap limit, a source in a language no provider reads counts only if it spells
    // the name: a Kotlin file that never does cannot leave a Java answer incomplete.
    if question::screens(coverage)
        && let Some(absent) = craft_platform::search::absent(
            root,
            &coverage.unindexed,
            question::term(question),
            &crate::project::secret_files(root),
            question::MAX_SCREENED_FILES,
            question::MAX_SCREENED_BYTES,
        )
    {
        coverage
            .unindexed
            .retain(|path| absent.binary_search(path).is_err());
        coverage.absent = absent;
    }
    if question::route(question, coverage)["answeredBy"] == "locate" {
        return Ok(None);
    }
    let under: Vec<&str> = question
        .scopes
        .iter()
        .filter(|scope| *scope != ".")
        .map(String::as_str)
        .collect();
    let mut result = store.query(&Query {
        field,
        value: &question.name,
        after: &question.after,
        limit: question.limit,
        source: None,
        kinds: &wanted,
        // An outline's document is its source, matched by the path field itself.
        under: if field == "path" { &[] } else { &under },
    })?;
    crate::evidence::verify(root, &mut result, true)?;
    let sources = result["sources"]
        .as_object_mut()
        .ok_or("invalid query sources")?;
    sources.retain(|path, source| {
        let current = source["verification"] == "verified-selected-source";
        if !current {
            coverage.changed.push(path.clone());
        }
        current
    });
    if !coverage.changed.is_empty() {
        let changed = &coverage.changed;
        result["results"]
            .as_array_mut()
            .ok_or("invalid query results")?
            .retain(|row| !changed.iter().any(|path| row["path"] == path.as_str()));
    }
    result["refresh"] = json!({
        "changed": refreshed["changed"], "deferred": refreshed["deferred"],
        "wallTimeMs": refreshed["wallTimeMs"]});
    Ok(Some(result))
}

/// Text view: the route, the index rows grouped by source, then literal matches.
fn literal(text: &mut String, search: &Value, label: &str) {
    let shown = crate::render::shown;
    let matches = search["matches"].as_array().map_or(&[][..], Vec::as_slice);
    text.push_str(&format!(
        "{label}: {} match(es){}\n",
        matches.len(),
        if search["truncated"] == true {
            format!(", truncated by {}", shown(&search["truncation"]))
        } else {
            String::new()
        }
    ));
    for found in matches {
        text.push_str(&format!(
            "  {}:{}: {}\n",
            shown(&found["path"]),
            shown(&found["line"]),
            shown(&found["text"])
        ));
    }
    if let Some(more) = search["moreFiles"]
        .as_array()
        .filter(|more| !more.is_empty())
    {
        text.push_str(&format!(
            "  also in {} file(s), lines not shown:\n",
            more.len()
        ));
        for path in more {
            text.push_str(&format!("  {}\n", shown(path)));
        }
    }
}

/// A literal `craft locate --term` result as text: matches, files whose lines did not fit,
/// what was skipped and reused. `--json` keeps the full receipt.
pub fn literal_text(result: &Value) -> String {
    let mut text = String::new();
    literal(&mut text, result, "literal search");
    let skipped: Vec<_> = result["skipped"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(reason, count)| {
            count
                .as_u64()
                .filter(|count| *count > 0)
                .map(|count| format!("{reason} {count}"))
        })
        .collect();
    if !skipped.is_empty() {
        text.push_str(&format!("skipped: {}\n", skipped.join(", ")));
    }
    if let Some(reused) = result["discovery"]["reused"].as_u64().filter(|n| *n > 0) {
        text.push_str(&format!(
            "reused {reused} term(s) validated earlier in this task\n"
        ));
    }
    if result["matches"].as_array().is_none_or(Vec::is_empty) {
        text.push_str("No match: not proof of absence.\n");
    }
    text
}

pub fn text(result: &Value) -> String {
    let shown = crate::render::shown;
    let route = &result["route"];
    let mut text = format!(
        "{} ({}): {} {} in {}",
        shown(&route["answeredBy"]),
        shown(&route["reason"]),
        shown(&route["question"]),
        shown(&route["value"]),
        route["scopes"]
            .as_array()
            .map(|scopes| scopes.iter().map(shown).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    );
    match &route["detail"] {
        Value::Object(detail) => {
            let gaps: Vec<_> = detail
                .iter()
                .map(|(name, value)| match value.get("count") {
                    Some(count) => format!("{name} {}", shown(count)),
                    None => format!(
                        "{name} {}",
                        value
                            .as_object()
                            .map(|counts| counts
                                .iter()
                                .map(|(ext, n)| format!("{ext} {}", shown(n)))
                                .collect::<Vec<_>>()
                                .join(" "))
                            .unwrap_or_default()
                    ),
                })
                .collect();
            text.push_str(&format!("; gaps: {}", gaps.join(", ")));
        }
        Value::Null => {}
        detail => text.push_str(&format!("; {}", shown(detail))),
    }
    text.push('\n');
    if let Some(qualifier) = route["qualifier"].as_str() {
        text.push_str(&format!(
            "matched by name {}; qualifier {qualifier} not resolved, so rows are every match of that name\n",
            shown(&route["name"])
        ));
    }
    let rows = result["results"].as_array();
    if rows.is_some() {
        text.push_str(&crate::evidence::render(result, false));
    }
    if result["gapSearch"].is_object() {
        literal(
            &mut text,
            &result["gapSearch"],
            "literal search of gap files",
        );
    } else if rows.is_none() {
        literal(&mut text, result, "literal search");
    }
    let any = |list: &Value| list.as_array().is_some_and(|list| !list.is_empty());
    if !any(&result["results"]) && !any(&result["gapSearch"]["matches"]) && !any(&result["matches"])
    {
        text.push_str(if route["complete"] == true {
            "No match: absent within this coverage.\n"
        } else {
            "No match: not proof of absence.\n"
        });
    }
    text
}
