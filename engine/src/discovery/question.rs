//! Structural lookups: Project Intelligence answers what it covers in the requested scope and
//! a literal search covers the rest, or the whole scope when the index cannot answer.
use super::scope;
use crate::values::js_length;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Declaration,
    Callers,
    Imports,
    Section,
    Outline,
    Mentions,
    Decisions,
    Key,
}

pub const ASKS: &[(&str, Ask)] = &[
    ("declaration", Ask::Declaration),
    ("callers", Ask::Callers),
    ("imports", Ask::Imports),
    ("section", Ask::Section),
    ("outline", Ask::Outline),
    ("mentions", Ask::Mentions),
    ("decisions", Ask::Decisions),
    ("key", Ask::Key),
];

/// Source code that could declare, call or import a name, whether or not a provider reads it.
const CODE: &[&str] = &[
    "c", "cc", "cjs", "clj", "cpp", "cs", "cts", "cxx", "dart", "ex", "exs", "go", "groovy", "h",
    "hh", "hpp", "hxx", "java", "js", "jsx", "kt", "kts", "lua", "m", "mjs", "mm", "mts", "php",
    "py", "pyi", "rb", "rs", "scala", "swift", "ts", "tsx",
];
/// Documents with headings.
const DOCUMENTS: &[&str] = &["adoc", "asciidoc", "markdown", "md", "org", "rst"];
/// Configuration files with keys.
const CONFIGURATION: &[&str] = &[
    "cfg",
    "conf",
    "ini",
    "json",
    "json5",
    "jsonc",
    "properties",
    "toml",
    "yaml",
    "yml",
];

impl Ask {
    pub fn name(self) -> &'static str {
        ASKS.iter().find(|(_, ask)| *ask == self).unwrap().0
    }

    /// The evidence field matched and whether an evidence kind answers this question. Kinds
    /// are `<language>:<role>`, so a new language answers without a change here.
    pub fn evidence(self) -> (&'static str, fn(&str) -> bool) {
        fn role(kind: &str) -> &str {
            kind.split_once(':').map_or("", |(_, role)| role)
        }
        match self {
            Ask::Declaration => ("name", |kind| {
                let role = role(kind);
                role == "declares" || role.starts_with("declares-")
            }),
            Ask::Callers => ("name", |kind| {
                matches!(role(kind), "invokes-syntax" | "references-syntax")
            }),
            Ask::Imports => ("import", |kind| {
                let role = role(kind);
                role == "imports" || role.starts_with("imports-") || role == "dynamic-import"
            }),
            Ask::Section => ("name", |kind| kind == "md:section"),
            Ask::Outline => ("path", |kind| kind == "md:section"),
            Ask::Mentions => ("mention", |kind| matches!(kind, "md:link" | "md:mention")),
            Ask::Decisions => ("title", |kind| kind == "md:decision"),
            Ask::Key => ("key", |kind| kind == "config:key"),
        }
    }

    /// Whether a source with this extension could hold an answer. A candidate that no
    /// provider answers for leaves the scope's coverage incomplete.
    pub fn candidate(self, path: &str) -> bool {
        let extension = path
            .rsplit_once('/')
            .map_or(path, |(_, name)| name)
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase());
        let Some(extension) = extension else {
            return false;
        };
        match self {
            Ask::Section | Ask::Outline | Ask::Mentions | Ask::Decisions => {
                DOCUMENTS.contains(&extension.as_str())
            }
            Ask::Key => CONFIGURATION.contains(&extension.as_str()),
            _ => CODE.contains(&extension.as_str()),
        }
    }
}

pub struct Question {
    pub ask: Ask,
    /// The value as asked.
    pub value: String,
    /// What the index and literal search match: the value, or for a qualified declaration or
    /// callers value (`Type.method`, `Type::method`, `module::fn`) its last segment.
    pub name: String,
    /// The qualifier left off `name`. Stored evidence keeps only the bare name, so rows are
    /// every match by name and the qualifier stays unresolved.
    pub qualifier: Option<String>,
    /// Normalized relative scopes; `.` is the whole root.
    pub scopes: Vec<String>,
    /// Rows per page, and the evidence ID a continued page starts after.
    pub limit: usize,
    pub after: String,
}

/// One question from `{"ask": name, "value": text, "paths": [scope...], "limit": 1..=200,
/// "after": id}`. An outline names one document, which is its only scope.
pub fn question(input: &Value) -> Result<Question, String> {
    let ask = input["ask"]
        .as_str()
        .and_then(|name| ASKS.iter().find(|(n, _)| *n == name))
        .map(|(_, ask)| *ask)
        .ok_or(
            "question must be declaration, callers, imports, section, outline, mentions, decisions or key",
        )?;
    let value = input["value"]
        .as_str()
        .filter(|v| !v.is_empty() && js_length(v) <= 256 && !v.contains(['\r', '\n', '\0']))
        .ok_or("question value must be one nonempty line of at most 256 characters")?
        .to_string();
    let limit = match input.get("limit") {
        None => 30,
        Some(limit) => crate::values::safe_integer(limit)
            .filter(|n| (1..=200).contains(n))
            .ok_or("limit must be an integer from 1 to 200")? as usize,
    };
    let after = match input.get("after") {
        None => String::new(),
        Some(after) => after
            .as_str()
            .filter(|id| crate::values::lower_hex(id, 64))
            .ok_or("after must be an evidence id")?
            .to_string(),
    };
    let paths = input["paths"].as_array().map_or(&[][..], Vec::as_slice);
    if paths.len() > 32 {
        return Err("paths must contain at most 32 relative scopes".into());
    }
    let mut scopes = Vec::new();
    for path in paths {
        let path = scope(path)?;
        if !scopes.contains(&path) {
            scopes.push(path);
        }
    }
    if ask == Ask::Outline {
        let file = scope(&json!(value))?;
        if file == "." || !scopes.is_empty() {
            return Err("an outline names one document and takes no paths".into());
        }
        return Ok(Question {
            ask,
            value: file.clone(),
            name: file.clone(),
            qualifier: None,
            scopes: vec![file],
            limit,
            after,
        });
    }
    if scopes.is_empty() || scopes.iter().any(|s| s == ".") {
        scopes = vec![".".into()];
    }
    let (name, qualifier) = match ask {
        Ask::Declaration | Ask::Callers => qualified(&value)?,
        // A path is mentioned by its link's resolved, root-relative spelling.
        Ask::Mentions => match value.strip_prefix("./") {
            Some(path) if !path.is_empty() => (path.to_string(), None),
            _ => (value.clone(), None),
        },
        _ => (value.clone(), None),
    };
    Ok(Question {
        ask,
        value,
        name,
        qualifier,
        scopes,
        limit,
        after,
    })
}

/// Split a declaration or callers value at its last `::`, `.` or `#` into the bare name the
/// evidence stores and its qualifier; a trailing `()` is dropped. A qualified value must end
/// in a name, or no lookup could match it.
fn qualified(value: &str) -> Result<(String, Option<String>), String> {
    let value = value.strip_suffix("()").unwrap_or(value);
    let split = ["::", ".", "#"]
        .iter()
        .filter_map(|separator| value.rfind(separator).map(|at| (at, at + separator.len())))
        .max();
    let Some((end, start)) = split else {
        return Ok((value.to_string(), None));
    };
    let (qualifier, name) = (&value[..end], &value[start..]);
    let identifier = name
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    if qualifier.is_empty() || !identifier {
        return Err(
            "a qualified value must end in a name, as in Type.method, Type::method or module::fn"
                .into(),
        );
    }
    Ok((name.to_string(), Some(qualifier.to_string())))
}

/// Whether `path` lies in one of the scopes, by whole path components.
pub fn within(path: &str, scopes: &[String]) -> bool {
    scopes.iter().any(|scope| {
        scope == "."
            || path
                .strip_prefix(scope.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// Gap files one combined answer may search literally; more falls back to searching the scope.
pub const MAX_GAP_FILES: usize = 200;

/// Bounds of the check that, past `MAX_GAP_FILES`, reads in-scope sources no provider reads
/// for the question's literal term: one that does not hold it cannot change the answer and no
/// longer counts as a gap. Past either bound nothing is left out.
pub const MAX_SCREENED_FILES: usize = 2_000;
pub const MAX_SCREENED_BYTES: usize = 16_777_216;

/// Coverage observed for one question's scope just before answering it.
#[derive(Default)]
pub struct Coverage {
    /// `.craft/project.json` enables Project Intelligence.
    pub enabled: bool,
    /// Another process, such as the session's background indexing, held the store for longer
    /// than the lookup waits.
    pub busy: bool,
    /// Why the store could not be refreshed or read, if it could not.
    pub unavailable: Option<String>,
    pub inventory_complete: bool,
    /// Scopes lying entirely under a consumer exclusion.
    pub excluded: Vec<String>,
    /// Consumer exclusions inside a scope; their sources are neither indexed nor searched, so
    /// an empty answer there is no absence.
    pub excluded_within: Vec<String>,
    /// In-scope sources whose provider answers the question but which are not extracted.
    pub pending: Vec<String>,
    pub failed: Vec<String>,
    /// In-scope sources that parsed with syntax errors: indexed outside them, searched too.
    pub partial: Vec<String>,
    /// In-scope candidate sources no provider answers for.
    pub unindexed: Vec<String>,
    /// Such sources read in full without the question's literal term: not gaps, since a
    /// source that never spells the name can neither declare, call nor mention it.
    pub absent: Vec<String>,
    /// Cited sources that changed after the refresh; their rows are left out.
    pub changed: Vec<String>,
}

impl Coverage {
    /// Every in-scope source the index cannot answer for, in path order.
    pub fn gaps(&self) -> Vec<String> {
        let mut gaps: Vec<_> = [
            &self.pending,
            &self.failed,
            &self.partial,
            &self.unindexed,
            &self.changed,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
        gaps.sort();
        gaps.dedup();
        gaps
    }
}

/// Whether the sources no provider reads are worth reading for the term before routing: only
/// when, counted whole, they would push the gaps past `MAX_GAP_FILES`, and the other gaps alone
/// stay within it. Below the limit the combined answer searches them anyway; when the other
/// gaps already pass it the lookup falls back to literal search whatever the reading finds.
pub fn screens(coverage: &Coverage) -> bool {
    let gaps = coverage.gaps();
    let unindexed: std::collections::BTreeSet<_> = coverage.unindexed.iter().collect();
    let others = gaps.iter().filter(|path| !unindexed.contains(path)).count();
    !coverage.unindexed.is_empty() && gaps.len() > MAX_GAP_FILES && others <= MAX_GAP_FILES
}

/// How one question is answered. Project Intelligence answers whenever it is enabled, readable
/// and fully inventoried for an unexcluded scope; sources it cannot answer for (`gaps`) are
/// searched literally beside it, up to `MAX_GAP_FILES`. Otherwise, or beyond that, literal
/// search answers the whole scope and `reason` names the first unmet condition.
pub fn route(question: &Question, coverage: &Coverage) -> Value {
    const SHOWN: usize = 8;
    let listed =
        |paths: &[String]| json!({"count": paths.len(), "paths": &paths[..paths.len().min(SHOWN)]});
    let gaps = coverage.gaps();
    let mut detail = Map::new();
    for (name, paths) in [
        ("pending", &coverage.pending),
        ("failed", &coverage.failed),
        ("partial", &coverage.partial),
        ("changed", &coverage.changed),
        ("excluded", &coverage.excluded_within),
        ("nameAbsent", &coverage.absent),
    ] {
        if !paths.is_empty() {
            detail.insert(name.into(), listed(paths));
        }
    }
    if !coverage.unindexed.is_empty() {
        let mut extensions = BTreeMap::<String, u64>::new();
        for path in &coverage.unindexed {
            let extension = path.rsplit_once('.').map_or("", |(_, e)| e);
            *extensions
                .entry(extension.to_ascii_lowercase())
                .or_default() += 1;
        }
        detail.insert("unindexed".into(), json!(extensions));
    }
    let (answered_by, reason, detail) = if !coverage.enabled {
        ("locate", "index-disabled", Value::Null)
    } else if coverage.busy {
        ("locate", "index-busy", Value::Null)
    } else if let Some(why) = &coverage.unavailable {
        ("locate", "index-unavailable", json!(why))
    } else if !coverage.excluded.is_empty() {
        ("locate", "scope-excluded", json!(coverage.excluded))
    } else if !coverage.inventory_complete {
        ("locate", "inventory-incomplete", Value::Null)
    } else if gaps.len() > MAX_GAP_FILES {
        ("locate", "scope-gaps", Value::Object(detail))
    } else if gaps.is_empty() && detail.is_empty() {
        ("intelligence", "covered", Value::Null)
    } else if gaps.is_empty() {
        ("intelligence", "covered", Value::Object(detail))
    } else {
        (
            "intelligence+locate",
            "gaps-searched",
            Value::Object(detail),
        )
    };
    let mut route = Map::from_iter([
        ("answeredBy".into(), json!(answered_by)),
        ("question".into(), json!(question.ask.name())),
        ("value".into(), json!(question.value)),
        ("scopes".into(), json!(question.scopes)),
        ("reason".into(), json!(reason)),
    ]);
    if let Some(qualifier) = &question.qualifier {
        route.insert("name".into(), json!(question.name));
        route.insert("qualifier".into(), json!(qualifier));
    }
    if !detail.is_null() {
        route.insert("detail".into(), detail);
    }
    Value::Object(route)
}

/// The literal text every source that could answer `question` spells: the name, target or
/// heading, or for an outline the heading marker.
pub fn term(question: &Question) -> &str {
    match question.ask {
        Ask::Outline => "#",
        // Every decision record has a title heading; a key is spelled by its last segment.
        Ask::Decisions if question.name == "*" => "#",
        Ask::Key => question.name.rsplit('.').next().unwrap_or(&question.name),
        _ => question.name.as_str(),
    }
}

/// The literal search for a question over `paths` (the gap files of a combined answer) or,
/// without them, over its whole scope: the spelled name, target or heading, or for an outline
/// the heading marker in that document.
pub fn literal(question: &Question, paths: Option<&[String]>) -> Value {
    let term = term(question);
    match paths {
        Some(paths) => json!({"terms": [term], "paths": paths, "maxFiles": paths.len().max(1)}),
        None => json!({"terms": [term], "paths": question.scopes}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(input: Value) -> Question {
        question(&input).unwrap()
    }

    #[test]
    fn questions_normalize_scopes_and_outlines_name_one_document() {
        let q = ask(json!({"ask": "callers", "value": "run", "paths": ["a/", "./a", "b"]}));
        assert_eq!(
            (q.ask, q.scopes),
            (Ask::Callers, vec!["a".into(), "b".into()])
        );
        assert_eq!(
            ask(json!({"ask": "declaration", "value": "X", "paths": ["a", "."]})).scopes,
            ["."]
        );
        let outline = ask(json!({"ask": "outline", "value": "./docs/guide.md"}));
        assert_eq!(
            (outline.value.as_str(), outline.scopes),
            ("docs/guide.md", vec!["docs/guide.md".into()])
        );
        for invalid in [
            json!({"ask": "grep", "value": "x"}),
            json!({"ask": "callers", "value": ""}),
            json!({"ask": "callers", "value": "a\nb"}),
            json!({"ask": "callers", "value": "x", "paths": ["../a"]}),
            json!({"ask": "outline", "value": "."}),
            json!({"ask": "outline", "value": "a.md", "paths": ["a"]}),
            json!({"ask": "callers", "value": "x", "limit": 0}),
            json!({"ask": "callers", "value": "x", "limit": 2.5}),
            json!({"ask": "callers", "value": "x", "after": "ABC"}),
        ] {
            assert!(question(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn qualified_declarations_and_callers_match_their_last_segment() {
        let parts = |ask_name: &str, value: &str| {
            let q = ask(json!({"ask": ask_name, "value": value}));
            (q.name, q.qualifier)
        };
        let some = |name: &str, qualifier: &str| (name.to_string(), Some(qualifier.to_string()));
        assert_eq!(
            parts("callers", "DiscountPolicy.applyDiscount"),
            some("applyDiscount", "DiscountPolicy")
        );
        assert_eq!(
            parts("callers", "prompt::request"),
            some("request", "prompt")
        );
        assert_eq!(
            parts("declaration", "crate::delivery::plan()"),
            some("plan", "crate::delivery")
        );
        assert_eq!(parts("callers", "Order#total"), some("total", "Order"));
        assert_eq!(
            parts("callers", "com.shop.Policy.apply"),
            some("apply", "com.shop.Policy")
        );
        assert_eq!(parts("callers", "Vec::<u8>::new"), some("new", "Vec::<u8>"));
        assert_eq!(parts("callers", "run()"), ("run".into(), None));
        assert_eq!(parts("callers", "run"), ("run".into(), None));
        // Imports and sections keep their dots.
        assert_eq!(parts("imports", "./state.js"), ("./state.js".into(), None));
        assert_eq!(
            parts("section", "Release 0.0.3"),
            ("Release 0.0.3".into(), None)
        );
        for invalid in ["Type.", "::run", "Type::<T>", "a.b-c", ".run"] {
            assert!(
                question(&json!({"ask": "callers", "value": invalid})).is_err(),
                "{invalid}"
            );
        }
        let q = ask(json!({"ask": "callers", "value": "prompt::request", "paths": ["src"]}));
        let routed = route(&q, &Coverage::default());
        assert_eq!(
            (&routed["value"], &routed["name"], &routed["qualifier"]),
            (
                &json!("prompt::request"),
                &json!("request"),
                &json!("prompt")
            )
        );
        assert_eq!(
            literal(&q, None),
            json!({"terms": ["request"], "paths": ["src"]})
        );
        let plain = route(
            &ask(json!({"ask": "callers", "value": "run"})),
            &Coverage::default(),
        );
        assert!(plain.get("name").is_none() && plain.get("qualifier").is_none());
    }

    #[test]
    fn candidates_follow_the_question_family() {
        assert!(Ask::Callers.candidate("src/lib.RS"));
        assert!(Ask::Declaration.candidate("a/b.tsx"));
        assert!(!Ask::Declaration.candidate("README.md"));
        assert!(Ask::Section.candidate("docs/a.rst"));
        assert!(!Ask::Section.candidate("Makefile"));
        assert!(!Ask::Imports.candidate("dir.d/notes"));
    }

    #[test]
    fn hard_conditions_fall_back_and_gaps_are_searched_beside_the_index() {
        let q = ask(json!({"ask": "callers", "value": "run", "paths": ["src"]}));
        let covered = Coverage {
            enabled: true,
            inventory_complete: true,
            ..Coverage::default()
        };
        let decided = |coverage: &Coverage| {
            let route = route(&q, coverage);
            (route["answeredBy"].clone(), route["reason"].clone())
        };
        assert_eq!(decided(&covered), (json!("intelligence"), json!("covered")));
        let paths = |list: &[&str]| list.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        // Each case also fails every later condition, so order decides the reason.
        let mut coverage = Coverage {
            enabled: true,
            busy: true,
            unavailable: Some("project evidence is unreadable".into()),
            inventory_complete: false,
            excluded: paths(&["src"]),
            excluded_within: Vec::new(),
            pending: paths(&["src/B.java"]),
            failed: paths(&["src/A.java"]),
            partial: Vec::new(),
            unindexed: paths(&["src/lib.rs", "src/x.RS", "src/a.py"]),
            changed: paths(&["src/A.java"]),
            absent: Vec::new(),
        };
        assert_eq!(
            decided(&Coverage {
                enabled: false,
                ..Coverage::default()
            }),
            (json!("locate"), json!("index-disabled"))
        );
        for reason in [
            "index-busy",
            "index-unavailable",
            "scope-excluded",
            "inventory-incomplete",
        ] {
            assert_eq!(decided(&coverage), (json!("locate"), json!(reason)));
            match reason {
                "index-busy" => coverage.busy = false,
                "index-unavailable" => coverage.unavailable = None,
                "scope-excluded" => coverage.excluded.clear(),
                _ => coverage.inventory_complete = true,
            }
        }
        let combined = route(&q, &coverage);
        assert_eq!(
            (&combined["answeredBy"], &combined["reason"]),
            (&json!("intelligence+locate"), &json!("gaps-searched"))
        );
        assert_eq!(
            combined["detail"],
            json!({"pending": {"count": 1, "paths": ["src/B.java"]}, "failed": {"count": 1, "paths": ["src/A.java"]},
                "changed": {"count": 1, "paths": ["src/A.java"]}, "unindexed": {"py": 1, "rs": 2}})
        );
        assert_eq!(
            coverage.gaps(),
            [
                "src/A.java",
                "src/B.java",
                "src/a.py",
                "src/lib.rs",
                "src/x.RS"
            ]
        );
        let many = (0..=MAX_GAP_FILES).map(|i| format!("src/{i}.rs")).collect();
        let too_many = route(
            &q,
            &Coverage {
                unindexed: many,
                ..covered
            },
        );
        assert_eq!(
            (&too_many["answeredBy"], &too_many["reason"]),
            (&json!("locate"), &json!("scope-gaps"))
        );
        assert_eq!(too_many["detail"]["unindexed"]["rs"], MAX_GAP_FILES + 1);
        // Exclusions inside the scope leave the index answering but are named beside it.
        let partly = route(
            &q,
            &Coverage {
                enabled: true,
                inventory_complete: true,
                excluded_within: paths(&["src/vendor"]),
                ..Coverage::default()
            },
        );
        assert_eq!(
            (&partly["answeredBy"], &partly["reason"], &partly["detail"]),
            (
                &json!("intelligence"),
                &json!("covered"),
                &json!({"excluded": {"count": 1, "paths": ["src/vendor"]}})
            )
        );
    }

    #[test]
    fn unread_sources_count_against_the_limit_only_when_they_spell_the_name() {
        let q = ask(json!({"ask": "callers", "value": "Store.save", "paths": ["."]}));
        assert_eq!(term(&q), "save");
        let kotlin = |n: usize| (0..n).map(|i| format!("k/{i:03}.kt")).collect::<Vec<_>>();
        let at = |unindexed: Vec<String>, absent: Vec<String>| Coverage {
            enabled: true,
            inventory_complete: true,
            unindexed,
            absent,
            ..Coverage::default()
        };
        // Under the limit the combined answer searches every gap; nothing is screened.
        assert!(!screens(&at(kotlin(MAX_GAP_FILES), Vec::new())));
        assert!(!screens(&Coverage {
            pending: kotlin(MAX_GAP_FILES + 1),
            ..at(Vec::new(), Vec::new())
        }));
        let over = at(kotlin(MAX_GAP_FILES + 1), Vec::new());
        assert!(screens(&over));
        // Other gaps at the limit leave room for one unread source; past it nothing does.
        let java = |n: usize| (0..n).map(|i| format!("j/{i:03}.java")).collect::<Vec<_>>();
        assert!(screens(&Coverage {
            pending: java(MAX_GAP_FILES),
            ..at(kotlin(1), Vec::new())
        }));
        let crowded = Coverage {
            pending: java(MAX_GAP_FILES + 1),
            ..at(kotlin(1), Vec::new())
        };
        assert!(!screens(&crowded));
        assert_eq!(route(&q, &crowded)["reason"], "scope-gaps");
        assert_eq!(route(&q, &over)["reason"], "scope-gaps");
        // Over it, with no unread source spelling the name, the index answers alone.
        let none = at(Vec::new(), kotlin(MAX_GAP_FILES + 1));
        let answered = route(&q, &none);
        assert_eq!(
            (&answered["answeredBy"], &answered["reason"]),
            (&json!("intelligence"), &json!("covered"))
        );
        assert_eq!(answered["detail"]["nameAbsent"]["count"], MAX_GAP_FILES + 1);
        assert!(none.gaps().is_empty());
        // One that does spell it stays a gap and is searched beside the index.
        let one = at(vec!["k/Use.kt".into()], kotlin(MAX_GAP_FILES + 1));
        let searched = route(&q, &one);
        assert_eq!(
            (&searched["reason"], &searched["detail"]["unindexed"]),
            (&json!("gaps-searched"), &json!({"kt": 1}))
        );
        assert_eq!(one.gaps(), ["k/Use.kt"]);
        // So many do that they alone pass the limit: literal search, as before.
        let many = at(kotlin(MAX_GAP_FILES + 1), kotlin(5));
        assert_eq!(route(&q, &many)["reason"], "scope-gaps");
    }

    #[test]
    fn literal_searches_cover_the_scope_or_only_the_gap_files() {
        let q = ask(json!({"ask": "imports", "value": "./state.js", "paths": ["src"]}));
        assert_eq!(
            literal(&q, None),
            json!({"terms": ["./state.js"], "paths": ["src"]})
        );
        let gaps = ["src/a.ts".to_string(), "src/b.ts".to_string()];
        assert_eq!(
            literal(&q, Some(&gaps)),
            json!({"terms": ["./state.js"], "paths": gaps, "maxFiles": 2})
        );
        let outline = ask(json!({"ask": "outline", "value": "docs/a.md"}));
        assert_eq!(
            literal(&outline, None),
            json!({"terms": ["#"], "paths": ["docs/a.md"]})
        );
        assert!(within("src/a/b.java", &["src/a".into()]));
        assert!(!within("src/ab.java", &["src/a".into()]));
        assert!(within("x", &[".".into()]));
    }
}
