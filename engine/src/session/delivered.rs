//! What a session's hooks delivered to the model: context bytes, Project Intelligence answers,
//! standards findings, empty test runs and resumes. The record bounds what is injected (an
//! answer budget per context window, no identical answer twice) and is what the session
//! summary counts. It holds counts and short hashes, never the delivered text.
//!
//! `{formatVersion: 1, context: {hooks, bytes, dropped}, answers: {delivered, bytes, repeated,
//! overBudget, window: {bytes, keys, sections}}, findings: {raised, fixed, open: {<scope>: [key]},
//! kept: {<scope>: [key]}, kinds: {<kind>: {raised, fixed}}, rules: {<rule>: {id, raised,
//! fixed}}}, tests: {empty, refuted, refutedBy}, hooks: {failed}, evidence: {overstated, contradicted,
//! stale}, resumes, refused, asks: [key], shown?, next?}`; `Null` is no record. `tests.refuted` counts
//! declared passing verifications refused because the test run deciding the tree failed, one per
//! run (`refutedBy` identifies the last).
//! `evidence` counts what the change record said: completions reported while steps the
//! project requires were unmet, and the contradicted and stale steps a turn's end named. A field or a finding kind this version does not know is
//! kept and not counted, so a record a later version wrote still reads. `kept` holds the open findings an edit of their file left in place after the model
//! was told them: the session's dismissed findings. A finding key is `<kind>:<rule><finding>`,
//! eight hex digits each, so a fixed or kept finding still names its rule.
//! `answers.window.sections` maps each part of the start text the model holds to a hash of the
//! text it was last given; a compaction drops it with the rest of the window.
//! `asks` holds hashes of the commands refused because a rule asks first and the host cannot.
//! `searches` counts the searches the model ran that a hook lookup could answer: `{seen,
//! answered, skipped: {<reason>: n}, withheld: {<reason>: n}, calls: [key]}`, one outcome per
//! tool call (`calls` remembers the hashes of recent call ids, so a replayed event counts once),
//! never the search's text. `seen` is `answered` plus every skip.
//! `hooks.failed` counts delivery hooks that failed to decide and so gave no answer. `shown` is the last
//! summary line the user was shown and `next` the next step said last; `ledgered` identifies
//! what the repository's value ledger was last given for the session.
use serde_json::{Map, Value, json};

/// Bytes of Project Intelligence answers one context window receives. A compaction starts a
/// new window: what was answered before it is no longer in the model's context.
pub const ANSWER_WINDOW_BYTES: u64 = 16_384;
/// How many delivered answers a window remembers, to keep an identical one from repeating.
const ANSWER_KEYS: usize = 64;
/// How many tool calls the record remembers, so an event the host replays counts once.
const SEARCH_CALLS: usize = 64;
/// How many parts of the start text a window remembers, and the longest name of one.
const SECTIONS: usize = 32;
const SECTION_BYTES: usize = 64;
/// How many refused commands the record remembers, to answer a retry in short.
const ASK_KEYS: usize = 32;
/// How many reasons a record counts per map; a later version's reasons fit beside these.
const SEARCH_REASONS: usize = 32;
/// Why an eligible search got no answer, and how the session view says it.
pub const SEARCH_SKIPS: &[(&str, &str)] = &[
    ("not-code", "not about code"),
    ("not-identifier", "not an identifier"),
    ("unsupported-form", "a form Craft does not read"),
    ("other-checkout", "searches another checkout"),
    ("index-not-ready", "index not ready"),
    ("over-time", "over the time budget"),
    ("withheld", "incomplete answer withheld"),
    ("repeated", "answer already given"),
    ("answer-budget", "answer budget spent"),
    ("context-taken", "other context took its place"),
    ("failed", "lookup failed"),
];
/// How many files with open findings, and open findings per file, the record remembers.
const OPEN_SCOPES: usize = 64;
const OPEN_KEYS: usize = 32;
/// Longest scope name (a project-relative path) kept.
const SCOPE_BYTES: usize = 512;
const SHOWN_BYTES: usize = 512;
const KEY: usize = 16;
/// Half a finding key: the part that names its rule, and the part that names the finding.
const PART: usize = 8;
/// How many rules a session record counts by name; findings of further rules count only in
/// the totals and their kind.
pub const RULES: usize = 64;
/// Longest rule name (`<standard>/<rule>`) kept.
pub const RULE_BYTES: usize = 128;
/// The kind of finding a test change that weakens what the suite checks is.
pub const WEAKENED_TESTS: &str = "weakened tests";
/// The kinds of finding a check reports, by the letter that starts its key, and their names.
pub const KINDS: &[(char, &str)] = &[
    ('a', "standards"),
    ('r', "declared rules"),
    ('d', "module boundaries"),
    ('c', "commit messages"),
    ('m', "design-debt markers"),
    ('t', WEAKENED_TESTS),
];

fn count(value: &Value) -> u64 {
    value.as_u64().unwrap_or(0)
}

fn keys(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|key| key.as_str().map(str::to_owned))
        .collect()
}

fn valid_count(value: Option<&Value>) -> bool {
    value.is_none_or(Value::is_u64)
}

fn valid_keys(value: Option<&Value>, most: usize) -> bool {
    value.is_none_or(|keys| {
        keys.as_array().is_some_and(|keys| {
            keys.len() <= most
                && keys
                    .iter()
                    .all(|key| key.as_str().is_some_and(|k| !k.is_empty() && k.len() <= 64))
        })
    })
}

/// `kinds` and `rules` of a record's findings: bounded maps of counts, each rule named.
fn valid_tallies(findings: &Value) -> bool {
    let tally = |value: &Value, named: bool| {
        value.as_object().is_some_and(|tally| {
            tally.iter().all(|(field, value)| match field.as_str() {
                "raised" | "fixed" => value.is_u64(),
                "id" => named && value.as_str().is_some_and(valid_rule),
                _ => true,
            }) && (!named || tally.contains_key("id"))
        })
    };
    let kinds = findings.get("kinds").is_none_or(|kinds| {
        kinds.as_object().is_some_and(|kinds| {
            kinds.iter().all(|(kind, counts)| {
                let mut letters = kind.chars();
                letters.next().is_some_and(|k| k.is_ascii_lowercase())
                    && letters.next().is_none()
                    && tally(counts, false)
            })
        })
    });
    let rules = findings.get("rules").is_none_or(|rules| {
        rules.as_object().is_some_and(|rules| {
            rules.len() <= RULES
                && rules.iter().all(|(part, counts)| {
                    part.len() == PART
                        && part.bytes().all(|b| b.is_ascii_hexdigit())
                        && tally(counts, true)
                })
        })
    });
    kinds && rules
}

fn valid_rule(id: &str) -> bool {
    !id.is_empty() && id.len() <= RULE_BYTES
}

/// A section of the record: an object or absent. A field this version does not know is a
/// later version's and stays.
fn section<'a>(record: &'a Value, name: &str) -> Result<&'a Value, String> {
    let section = &record[name];
    if matches!(section, Value::Null | Value::Object(_)) {
        Ok(section)
    } else {
        Err("invalid session delivery record".into())
    }
}

/// A delivery record as this module writes it; `Null` is no record.
pub fn validate(record: &Value) -> Result<(), String> {
    if record.is_null() {
        return Ok(());
    }
    let invalid = || "invalid session delivery record".to_string();
    let context = section(record, "context")?;
    let answers = section(record, "answers")?;
    let window = section(answers, "window")?;
    let findings = section(record, "findings")?;
    let tests = section(record, "tests")?;
    let hooks = section(record, "hooks")?;
    let evidence = section(record, "evidence")?;
    let searches = section(record, "searches")?;
    let counts = [
        context.get("hooks"),
        context.get("bytes"),
        context.get("dropped"),
        answers.get("delivered"),
        answers.get("bytes"),
        answers.get("repeated"),
        answers.get("overBudget"),
        window.get("bytes"),
        findings.get("raised"),
        findings.get("fixed"),
        tests.get("empty"),
        tests.get("refuted"),
        hooks.get("failed"),
        evidence.get("overstated"),
        evidence.get("contradicted"),
        evidence.get("stale"),
        record.get("resumes"),
        record.get("refused"),
        searches.get("seen"),
        searches.get("answered"),
    ];
    let reasons = |name: &str| {
        searches.get(name).is_none_or(|map| {
            map.as_object().is_some_and(|map| {
                map.len() <= SEARCH_REASONS
                    && map
                        .iter()
                        .all(|(reason, n)| reason.len() <= 64 && n.is_u64())
            })
        })
    };
    let scoped = |name: &str| match findings.get(name) {
        None => true,
        Some(Value::Object(open)) => {
            open.len() <= OPEN_SCOPES
                && open.iter().all(|(scope, keys)| {
                    scope.len() <= SCOPE_BYTES && valid_keys(Some(keys), OPEN_KEYS)
                })
        }
        Some(_) => false,
    };
    let open = scoped("open") && scoped("kept") && valid_tallies(findings);
    let line = |name: &str| {
        record
            .get(name)
            .is_none_or(|line| line.as_str().is_some_and(|l| l.len() <= SHOWN_BYTES))
    };
    let shown = line("shown") && line("next") && line("ledgered");
    if record["formatVersion"] != 1
        || !counts.into_iter().all(valid_count)
        || !valid_keys(window.get("keys"), ANSWER_KEYS)
        || !valid_sections(window.get("sections"))
        || !valid_keys(searches.get("calls"), SEARCH_CALLS)
        || !valid_keys(record.get("asks"), ASK_KEYS)
        || !reasons("skipped")
        || !reasons("withheld")
        || !open
        || !shown
    {
        return Err(invalid());
    }
    Ok(())
}

fn valid_sections(value: Option<&Value>) -> bool {
    value.is_none_or(|sections| {
        sections.as_object().is_some_and(|sections| {
            sections.len() <= SECTIONS
                && sections.iter().all(|(name, key)| {
                    name.len() <= SECTION_BYTES
                        && key.as_str().is_some_and(|k| !k.is_empty() && k.len() <= 64)
                })
        })
    })
}

/// The identity of a part of the start text.
pub fn section_key(text: &str) -> String {
    crate::identity(&["start-section", text])[..KEY].to_string()
}

/// The parts of the start text the model holds in this context window, by name; `None` when
/// the record knows of none.
pub fn held_sections(record: &Value) -> Option<&Map<String, Value>> {
    record["answers"]["window"]["sections"]
        .as_object()
        .filter(|sections| !sections.is_empty())
}

/// The identity of an answer's text within a context window.
pub fn answer_key(answer: &Value) -> String {
    crate::digest(answer)[..KEY].to_string()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// The identity of one finding of `kind` (one letter per kind of check) across checks: its
/// standard, rule and message, not its line, so an edit above it does not make it new. The
/// first half names the rule, so a count can follow the rule after the finding is gone.
pub fn finding_key(kind: char, standard: &Value, rule: &Value, message: &Value) -> String {
    let identity = crate::identity(&[&text(standard), &text(rule), &text(message)]);
    format!("{kind}:{}{}", rule_part(standard, rule), &identity[..PART])
}

fn rule_part(standard: &Value, rule: &Value) -> String {
    crate::identity(&[&text(standard), &text(rule)])[..PART].to_string()
}

/// The name a report gives the rule of a finding: `<standard>/<rule>`, or the one of them a
/// finding has; `None` when it has neither or the name is too long to keep.
pub fn rule_name(standard: &Value, rule: &Value) -> Option<(String, String)> {
    let id = match (text(standard), text(rule)) {
        (standard, rule) if standard.is_empty() => rule,
        (standard, rule) if rule.is_empty() => standard,
        (standard, rule) => format!("{standard}/{rule}"),
    };
    valid_rule(&id).then(|| (rule_part(standard, rule), id))
}

/// The rule part of a finding key; `None` for a key of another shape.
fn key_rule(key: &str) -> Option<&str> {
    key.get(2..2 + PART)
        .filter(|_| key.len() == 2 + 2 * PART && key.as_bytes()[1] == b':')
}

/// The failing `verdicts` (`{standard, findings: [{rule, message, …}], …}`) of a check of
/// `kind` on file `scope`, without the findings the session was told there and has not fixed
/// since: an edit that leaves them in place hears only what is new. A verdict left with no
/// finding is dropped.
pub fn unheard(record: &Value, scope: &str, kind: char, verdicts: Vec<Value>) -> Vec<Value> {
    let heard = keys(&record["findings"]["open"][scope]);
    if heard.is_empty() {
        return verdicts;
    }
    verdicts
        .into_iter()
        .filter_map(|mut verdict| {
            let standard = verdict["standard"].clone();
            let findings = verdict.get_mut("findings")?.as_array_mut()?;
            findings.retain(|finding| {
                let key = finding_key(kind, &standard, &finding["rule"], &finding["message"]);
                !heard.contains(&key)
            });
            (!findings.is_empty()).then_some(verdict)
        })
        .collect()
}

/// Whether an answer may be delivered now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Deliver,
    /// The same text was already delivered in this context window.
    Repeated,
    /// The window's answer budget is spent.
    OverBudget,
}

/// Whether the window has room for no further answer, so its lookup need not run.
pub fn window_spent(record: &Value) -> bool {
    count(&record["answers"]["window"]["bytes"]) >= ANSWER_WINDOW_BYTES
}

/// Whether an answer with identity `key` and `bytes` of text may be delivered.
pub fn answer(record: &Value, key: &str, bytes: usize) -> Answer {
    let window = &record["answers"]["window"];
    if keys(&window["keys"]).iter().any(|k| k == key) {
        Answer::Repeated
    } else if count(&window["bytes"]).saturating_add(bytes as u64) > ANSWER_WINDOW_BYTES {
        Answer::OverBudget
    } else {
        Answer::Deliver
    }
}

/// One scope a check just covered: the file (or `commit`) it read, the kinds of finding it
/// looks for and the keys of those it found. A kind checked and not found is fixed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Checked {
    pub scope: String,
    pub kinds: String,
    pub keys: Vec<String>,
    /// The rule parts of `keys` with their names ([`rule_name`]), for counting by rule.
    pub rules: Vec<(String, String)>,
    /// The check followed an edit of the scope: a finding the model was told and that is
    /// still there was left in place by that edit.
    pub edited: bool,
}

impl Checked {
    /// Record `key` and its rule's name.
    pub fn found(&mut self, kind: char, standard: &Value, rule: &Value, message: &Value) {
        self.keys.push(finding_key(kind, standard, rule, message));
        if let Some(named) = rule_name(standard, rule)
            && !self.rules.contains(&named)
        {
            self.rules.push(named);
        }
    }
}

/// The outcome of one search the model ran that a hook lookup could answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Searched<'a> {
    /// The host's id of the tool call, when it gives one: an event it replays counts once.
    pub call: Option<&'a str>,
    /// Why it got no answer, one of [`SEARCH_SKIPS`]; `None` when it was answered.
    pub skipped: Option<&'static str>,
    /// Why an incomplete answer was withheld, for a `withheld` skip.
    pub withheld: Option<&'static str>,
}

/// What one hook delivered.
#[derive(Debug, Default)]
pub struct Delivery<'a> {
    /// Bytes of context the host was given; zero when the hook said nothing.
    pub context_bytes: usize,
    /// Pieces left out to stay under the host's ceiling.
    pub dropped: usize,
    /// A delivered Project Intelligence answer: its key and bytes.
    pub answer: Option<(&'a str, usize)>,
    /// The answer is the note that the index is not ready: it takes room in the window and is
    /// not repeated, but answered nothing.
    pub notice: bool,
    /// A search the model ran, and what became of it.
    pub search: Option<Searched<'a>>,
    /// An answer held back, and why.
    pub held: Option<Answer>,
    /// Scopes whose checks ran and whose findings, if any, the model was shown.
    pub checked: &'a [Checked],
    /// A test run that executed no test was reported.
    pub empty_test: bool,
    /// The task or checkpoint was restated after the host compacted the context.
    pub resume: bool,
    /// Parts of the start text in this output: name and, for one given whole, [`section_key`].
    /// One cut or left out is forgotten: what the model last read of it is not known.
    pub sections: &'a [(&'static str, Option<String>)],
}

fn add(target: &mut Value, by: u64) {
    *target = json!(count(target).saturating_add(by));
}

/// The record after `delivery`; `None` when it does not change.
pub fn recorded(record: &Value, delivery: &Delivery) -> Option<Value> {
    let mut next = if record.is_object() {
        record.clone()
    } else {
        json!({"formatVersion": 1})
    };
    if delivery.context_bytes > 0 {
        add(&mut next["context"]["hooks"], 1);
        add(&mut next["context"]["bytes"], delivery.context_bytes as u64);
    }
    add(&mut next["context"]["dropped"], delivery.dropped as u64);
    if let Some((key, bytes)) = delivery.answer {
        if !delivery.notice {
            add(&mut next["answers"]["delivered"], 1);
        }
        add(&mut next["answers"]["bytes"], bytes as u64);
        add(&mut next["answers"]["window"]["bytes"], bytes as u64);
        let mut seen = keys(&next["answers"]["window"]["keys"]);
        seen.retain(|k| k != key);
        seen.push(key.to_string());
        let excess = seen.len().saturating_sub(ANSWER_KEYS);
        seen.drain(..excess);
        next["answers"]["window"]["keys"] = json!(seen);
    }
    for (name, key) in delivery.sections {
        let held = held_sections(&next).map_or(0, Map::len);
        let Some(key) = key else {
            if let Some(sections) = next["answers"]["window"]["sections"].as_object_mut() {
                sections.shift_remove(*name);
            }
            continue;
        };
        let sections = &mut next["answers"]["window"]["sections"];
        if held < SECTIONS || sections.get(name).is_some() {
            sections[*name] = json!(key);
        }
    }
    match delivery.held {
        Some(Answer::Repeated) => add(&mut next["answers"]["repeated"], 1),
        Some(Answer::OverBudget) => add(&mut next["answers"]["overBudget"], 1),
        _ => {}
    }
    for checked in delivery.checked {
        if checked.scope.len() > SCOPE_BYTES {
            continue;
        }
        let covers = |key: &String| {
            key.chars()
                .next()
                .is_some_and(|k| checked.kinds.contains(k))
        };
        let before = keys(&next["findings"]["open"][checked.scope.as_str()]);
        let (covered, mut open): (Vec<String>, Vec<String>) = before.into_iter().partition(covers);
        let raised: Vec<&String> = checked
            .keys
            .iter()
            .filter(|k| !covered.contains(k))
            .collect();
        let fixed: Vec<&String> = covered
            .iter()
            .filter(|k| !checked.keys.contains(k))
            .collect();
        add(&mut next["findings"]["raised"], raised.len() as u64);
        add(&mut next["findings"]["fixed"], fixed.len() as u64);
        for key in &raised {
            tally(&mut next, key, "raised", &checked.rules);
        }
        for key in &fixed {
            tally(&mut next, key, "fixed", &checked.rules);
        }
        let mut kept: Vec<String> = keys(&next["findings"]["kept"][checked.scope.as_str()])
            .into_iter()
            .filter(|key| !fixed.contains(&key))
            .collect();
        if checked.edited {
            for key in covered.iter().filter(|k| checked.keys.contains(k)) {
                if !kept.contains(key) {
                    kept.push(key.clone());
                }
            }
        }
        for key in &checked.keys {
            if !open.contains(key) && open.len() < OPEN_KEYS {
                open.push(key.clone());
            }
        }
        kept.retain(|key| open.contains(key));
        // A scope checked again moves to the end, so the oldest is the one forgotten.
        let forgotten = scoped(&mut next, "open", &checked.scope, open);
        scoped(&mut next, "kept", &checked.scope, kept);
        if let Some(scopes) = next["findings"]["kept"].as_object_mut() {
            for scope in forgotten {
                scopes.shift_remove(&scope);
            }
        }
    }
    if let Some(search) = &delivery.search {
        next = searched(&next, search);
    }
    if delivery.empty_test {
        add(&mut next["tests"]["empty"], 1);
    }
    if delivery.resume {
        add(&mut next["resumes"], 1);
    }
    pruned(&mut next);
    (next != *record && next != json!({"formatVersion": 1})).then_some(next)
}

/// Replace `scope`'s keys in the findings' `field` map, moving it to the end and forgetting
/// the oldest scopes past the bound. Returns the scopes forgotten.
fn scoped(record: &mut Value, field: &str, scope: &str, keys: Vec<String>) -> Vec<String> {
    if !record["findings"][field].is_object() {
        record["findings"][field] = json!({});
    }
    let scopes = record["findings"][field]
        .as_object_mut()
        .expect("findings scope object");
    scopes.shift_remove(scope);
    let mut forgotten = Vec::new();
    if !keys.is_empty() {
        while scopes.len() >= OPEN_SCOPES {
            let Some(oldest) = scopes.keys().next().cloned() else {
                break;
            };
            scopes.shift_remove(&oldest);
            forgotten.push(oldest);
        }
        scopes.insert(scope.to_string(), json!(keys));
    }
    forgotten
}

/// Count `key` as `field` (raised or fixed) for its kind and, when the rule is named in
/// `rules` or already counted, for its rule.
fn tally(record: &mut Value, key: &str, field: &str, rules: &[(String, String)]) {
    if let Some(kind) = key
        .chars()
        .next()
        .filter(|kind| KINDS.iter().any(|(k, _)| k == kind))
    {
        add(&mut record["findings"]["kinds"][kind.to_string()][field], 1);
    }
    let Some(part) = key_rule(key) else {
        return;
    };
    let known = record["findings"]["rules"].get(part).is_some();
    let named = rules.iter().find(|(p, _)| p == part);
    let room = record["findings"]["rules"]
        .as_object()
        .is_none_or(|rules| rules.len() < RULES);
    if known || (named.is_some() && room) {
        let counts = &mut record["findings"]["rules"][part];
        if let Some((_, id)) = named.filter(|_| counts.get("id").is_none()) {
            counts["id"] = json!(id);
        }
        add(&mut counts[field], 1);
    }
}

/// Drop zero counts and empty lists `add` and indexing created, so an unchanged record
/// compares equal and a record holds only what happened.
fn pruned(value: &mut Value) {
    if let Value::Object(map) = value {
        let empty = |value: &Value| match value {
            Value::Null => true,
            Value::Number(number) => number.as_u64() == Some(0),
            Value::Array(list) => list.is_empty(),
            Value::Object(map) => map.is_empty(),
            _ => false,
        };
        for child in map.values_mut() {
            pruned(child);
        }
        let kept: Map<String, Value> = std::mem::take(map)
            .into_iter()
            .filter(|(_, child)| !empty(child))
            .collect();
        *map = kept;
    }
}

/// The record when the context is compacted: the answer window starts afresh. `None` when
/// there is no window to reset.
pub fn new_window(record: &Value) -> Option<Value> {
    let window = record["answers"].get("window")?;
    if !window.is_object() {
        return None;
    }
    let mut next = record.clone();
    next["answers"]
        .as_object_mut()
        .expect("answers object")
        .shift_remove("window");
    pruned(&mut next);
    Some(next)
}

/// The record after one search: counted once per tool call, as answered or with the reason it
/// was skipped.
pub fn searched(record: &Value, search: &Searched) -> Value {
    let mut next = if record.is_object() {
        record.clone()
    } else {
        json!({"formatVersion": 1})
    };
    if let Some(call) = search.call {
        let key = crate::identity(&["search-call", call])[..KEY].to_string();
        let mut calls = keys(&next["searches"]["calls"]);
        if calls.contains(&key) {
            return next;
        }
        calls.push(key);
        let excess = calls.len().saturating_sub(SEARCH_CALLS);
        calls.drain(..excess);
        next["searches"]["calls"] = json!(calls);
    }
    add(&mut next["searches"]["seen"], 1);
    let fits = |map: &Value, name: &str| {
        map.as_object()
            .is_none_or(|map| map.contains_key(name) || map.len() < SEARCH_REASONS)
    };
    match search.skipped {
        None => add(&mut next["searches"]["answered"], 1),
        Some(reason) if fits(&next["searches"]["skipped"], reason) => {
            add(&mut next["searches"]["skipped"][reason], 1);
            if let Some(withheld) = search
                .withheld
                .filter(|w| reason == "withheld" && fits(&next["searches"]["withheld"], w))
            {
                add(&mut next["searches"]["withheld"][withheld], 1);
            }
        }
        // Past the bound a skip still counts, under `failed`, so the totals reconcile.
        Some(_) => add(&mut next["searches"]["skipped"]["failed"], 1),
    }
    next
}

/// The session's searches: `{searches, answered, skipped, reasons: {<reason>: n}, withheld:
/// {<reason>: n}}`, where `searches` is `answered` plus `skipped` and `skipped` the sum of
/// `reasons`.
pub fn searches(record: &Value) -> Value {
    let section = &record["searches"];
    let map = |name: &str| {
        let mut counts = Map::new();
        for (reason, n) in section[name].as_object().into_iter().flatten() {
            if count(n) > 0 {
                counts.insert(reason.clone(), json!(count(n)));
            }
        }
        counts
    };
    let reasons = map("skipped");
    let skipped: u64 = reasons.values().map(count).sum();
    let answered = count(&section["answered"]);
    json!({
        "searches": answered + skipped,
        "answered": answered,
        "skipped": skipped,
        "reasons": reasons,
        "withheld": map("withheld"),
    })
}

/// One line on the session's searches, from [`searches`]; `None` before any search.
pub fn searches_line(view: &Value) -> Option<String> {
    let total = count(&view["searches"]);
    if total == 0 {
        return None;
    }
    let mut line = format!(
        "Searches: {total} seen, {} answered, {} skipped",
        count(&view["answered"]),
        count(&view["skipped"])
    );
    let label = |reason: &str| {
        SEARCH_SKIPS
            .iter()
            .find(|(r, _)| *r == reason)
            .map_or(reason.to_string(), |(_, label)| label.to_string())
    };
    let mut reasons: Vec<(String, u64)> = view["reasons"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(reason, n)| (reason.clone(), count(n)))
        .collect();
    reasons.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if !reasons.is_empty() {
        let parts: Vec<String> = reasons
            .iter()
            .map(|(reason, n)| format!("{n} {}", label(reason)))
            .collect();
        line.push_str(&format!(": {}", parts.join(", ")));
    }
    Some(line)
}

/// The identity of a tool call that proposes `command` from `directory`: the command's half
/// names it across calls, the call's half tells a retry from another package's hook judging
/// the same call.
pub fn proposal_key(command: &str, directory: &str, call: &str) -> String {
    let command = &crate::identity(&[command, directory])[..KEY];
    format!("{command}:{}", &crate::identity(&[call])[..PART])
}

/// Whether the session already had the command of `proposal` refused at another call.
pub fn refused_before(record: &Value, proposal: &str) -> bool {
    let command = proposal.split(':').next().unwrap_or(proposal);
    keys(&record["asks"])
        .iter()
        .any(|kept| kept != proposal && kept.split(':').next() == Some(command))
}

/// The record after the project's safety policy refused one command; `proposal` identifies it
/// where a rule asks first and the host cannot, so a retry is told apart. The first refusal of
/// a command stands for its retries, and the oldest command makes room for a new one.
pub fn refusal(record: &Value, proposal: Option<&str>) -> Value {
    let mut next = if record.is_object() {
        record.clone()
    } else {
        json!({"formatVersion": 1})
    };
    add(&mut next["refused"], 1);
    if let Some(proposal) = proposal.filter(|proposal| !refused_before(record, proposal)) {
        let mut asks = keys(&next["asks"]);
        if !asks.iter().any(|kept| kept == proposal) {
            asks.push(proposal.to_owned());
        }
        let extra = asks.len().saturating_sub(ASK_KEYS);
        next["asks"] = json!(asks.split_off(extra));
    }
    next
}

/// The record after a declared passing verification was refused because the test run that
/// decides the current tree failed. `run` identifies that run: refusing the same pass over the
/// same run again counts nothing more.
pub fn refutation(record: &Value, run: &str) -> Value {
    let mut next = if record.is_object() {
        record.clone()
    } else {
        json!({"formatVersion": 1})
    };
    if next["tests"]["refutedBy"] != run {
        add(&mut next["tests"]["refuted"], 1);
        next["tests"]["refutedBy"] = json!(run);
    }
    next
}

/// The record after the change record was said: `overstated` when a completion was reported
/// while required steps were unmet, and the contradicted and stale steps named.
pub fn change_record(record: &Value, overstated: bool, contradicted: u64, stale: u64) -> Value {
    let mut next = if record.is_object() {
        record.clone()
    } else {
        json!({"formatVersion": 1})
    };
    if overstated {
        add(&mut next["evidence"]["overstated"], 1);
    }
    if contradicted > 0 {
        add(&mut next["evidence"]["contradicted"], contradicted);
    }
    if stale > 0 {
        add(&mut next["evidence"]["stale"], stale);
    }
    next
}

/// The record after a delivery hook failed to decide: counted, so a hook that gave no answer
/// is not mistaken for one with nothing to say. (A hook whose input it could not read does not
/// know its session; `craft doctor` counts those.)
pub fn hook_failure(record: &Value) -> Value {
    let mut next = if record.is_object() {
        record.clone()
    } else {
        json!({"formatVersion": 1})
    };
    add(&mut next["hooks"]["failed"], 1);
    next
}

/// The session's findings per kind (`{<kind name>: {raised, fixed, dismissed, leftOpen}}`)
/// and per named rule (`{<rule name>: {…}}`), without zero counts. Findings of a rule the
/// record could not name count only per kind.
pub fn findings(record: &Value) -> Value {
    let open = scoped_keys(record, "open");
    let kept = scoped_keys(record, "kept");
    let state = |key: &String| {
        if kept.contains(key) {
            "dismissed"
        } else {
            "leftOpen"
        }
    };
    let mut kinds = json!({});
    for (letter, name) in KINDS {
        let counts = &record["findings"]["kinds"][letter.to_string()];
        let mut entry =
            json!({"raised": count(&counts["raised"]), "fixed": count(&counts["fixed"])});
        for key in open.iter().filter(|key| key.starts_with(*letter)) {
            add(&mut entry[state(key)], 1);
        }
        kinds[*name] = entry;
    }
    let mut rules = json!({});
    for (part, counts) in record["findings"]["rules"]
        .as_object()
        .into_iter()
        .flatten()
    {
        let Some(id) = counts["id"].as_str() else {
            continue;
        };
        let entry = &mut rules[id];
        add(&mut entry["raised"], count(&counts["raised"]));
        add(&mut entry["fixed"], count(&counts["fixed"]));
        for key in open
            .iter()
            .filter(|key| key_rule(key) == Some(part.as_str()))
        {
            add(&mut entry[state(key)], 1);
        }
    }
    let mut result = json!({"kinds": kinds, "rules": rules});
    pruned(&mut result);
    for field in ["kinds", "rules"] {
        if result.get(field).is_none() {
            result[field] = json!({});
        }
    }
    result
}

fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The keys of the findings' `field` map (`open` or `kept`), across scopes.
fn scoped_keys(record: &Value, field: &str) -> Vec<String> {
    record["findings"][field]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(_, keys)| self::keys(keys))
        .collect()
}

/// The counts the session summary shows: `{findingsRaised, findingsFixed, findingsDismissed,
/// findingsLeftOpen, emptyTestRuns, testsRefuted, completionsOverstated, claimsContradicted,
/// evidenceStale, lookupsAnswered, resumes, commandsRefused, hookFailures}`.
/// A finding still open is dismissed when an edit of its file left it in place after the
/// model was told it, and left open otherwise.
pub fn counts(record: &Value) -> Value {
    let open = scoped_keys(record, "open").len();
    let kept = scoped_keys(record, "kept").len();
    json!({
        "findingsRaised": count(&record["findings"]["raised"]),
        "findingsFixed": count(&record["findings"]["fixed"]),
        "findingsDismissed": kept,
        "findingsLeftOpen": open.saturating_sub(kept),
        "emptyTestRuns": count(&record["tests"]["empty"]),
        "testsRefuted": count(&record["tests"]["refuted"]),
        "completionsOverstated": count(&record["evidence"]["overstated"]),
        "claimsContradicted": count(&record["evidence"]["contradicted"]),
        "evidenceStale": count(&record["evidence"]["stale"]),
        "lookupsAnswered": count(&record["answers"]["delivered"]),
        "resumes": count(&record["resumes"]),
        "commandsRefused": count(&record["refused"]),
        "hookFailures": count(&record["hooks"]["failed"]),
    })
}

/// One line on what Craft did in the session, or `None` when it did none of it.
pub fn summary(record: &Value) -> Option<String> {
    let counts = counts(record);
    let of = |name: &str| count(&counts[name]);
    // Weakened tests are said on their own, beside the run facts, not among standards.
    let tests = &findings(record)["kinds"][WEAKENED_TESTS];
    let test = |state: &str| count(&tests[state]);
    let mut parts = Vec::new();
    let raised = of("findingsRaised").saturating_sub(test("raised"));
    if raised > 0 {
        let dismissed = match of("findingsDismissed").saturating_sub(test("dismissed")) {
            0 => String::new(),
            dismissed => format!(", {dismissed} left in place after an edit"),
        };
        parts.push(format!(
            "{} raised, {} fixed{dismissed}",
            counted(raised, "standards finding", "standards findings"),
            of("findingsFixed").saturating_sub(test("fixed"))
        ));
    }
    if test("raised") > 0 {
        parts.push(format!(
            "{} flagged, {} fixed",
            counted(test("raised"), "weakened test", "weakened tests"),
            test("fixed")
        ));
    }
    if of("emptyTestRuns") > 0 {
        parts.push(format!(
            "{} caught",
            counted(
                of("emptyTestRuns"),
                "test run that ran no test",
                "test runs that ran no test"
            )
        ));
    }
    if of("testsRefuted") > 0 {
        parts.push(format!(
            "{} refused after a failing test run",
            counted(
                of("testsRefuted"),
                "passing verification",
                "passing verifications"
            )
        ));
    }
    if of("completionsOverstated") > 0 {
        parts.push(format!(
            "{} reported while required steps were unmet",
            counted(of("completionsOverstated"), "completion", "completions")
        ));
    }
    if of("claimsContradicted") > 0 {
        parts.push(format!(
            "{} contradicted by what Craft observed",
            counted(
                of("claimsContradicted"),
                "reported result",
                "reported results"
            )
        ));
    }
    if of("lookupsAnswered") > 0 {
        parts.push(format!(
            "{} answered from the project index",
            counted(of("lookupsAnswered"), "lookup", "lookups")
        ));
    }
    if of("resumes") > 0 {
        parts.push(format!(
            "{} restored after compaction",
            counted(of("resumes"), "context", "contexts")
        ));
    }
    if of("commandsRefused") > 0 {
        parts.push(format!(
            "{} refused by the safety policy",
            counted(of("commandsRefused"), "command", "commands")
        ));
    }
    if of("hookFailures") > 0 {
        parts.push(counted(of("hookFailures"), "hook failure", "hook failures"));
    }
    (!parts.is_empty()).then(|| format!("Craft this session: {}", parts.join(" · ")))
}

/// The summary line to show the user now and the record remembering it, or `None` when
/// there is nothing to say or the same line was the last one shown.
pub fn summary_due(record: &Value) -> Option<(String, Value)> {
    match notice_due(record, true, None)? {
        (Some(line), next) => Some((line, next)),
        (None, _) => None,
    }
}

/// The turn-end notice: the session summary (with `summarize`) when it changed since it was
/// last shown, and `next` when it is not the next step said last, in one line; and the record
/// remembering both. A next step that no longer applies is forgotten without a word, so it
/// is said again when it returns. `None` when the record stays as it is.
pub fn notice_due(
    record: &Value,
    summarize: bool,
    next: Option<&str>,
) -> Option<(Option<String>, Value)> {
    let fits = |line: &str| line.len() <= SHOWN_BYTES;
    let summary = summarize
        .then(|| summary(record))
        .flatten()
        .filter(|line| fits(line) && record["shown"] != line.as_str());
    let next = next.filter(|next| fits(next));
    let said = next.filter(|next| record["next"] != *next);
    let forget = next.is_none() && record.get("next").is_some();
    if summary.is_none() && said.is_none() && !forget {
        return None;
    }
    let mut updated = if record.is_null() {
        json!({"formatVersion": 1})
    } else {
        record.clone()
    };
    if let Some(line) = &summary {
        updated["shown"] = json!(line);
    }
    match next {
        Some(next) => updated["next"] = json!(next),
        None => {
            updated
                .as_object_mut()
                .map(|fields| fields.shift_remove("next"));
        }
    }
    let line = match (summary, said) {
        (Some(summary), Some(next)) => Some(format!("{summary} · next: {next}")),
        (Some(summary), None) => Some(summary),
        (None, Some(next)) => Some(format!("Craft next: {next}")),
        (None, None) => None,
    };
    Some((line, updated))
}

#[cfg(test)]
mod tests;
