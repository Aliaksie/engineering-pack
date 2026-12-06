use super::*;
use crate::standards;

fn rule(extra: Value) -> Value {
    let mut rule = json!({"id": "no-axios", "severity": "error", "message": "Use the shared client",
        "match": {"files": ["web/**/*.ts"], "forbid": "from ['\"]axios['\"]"}});
    for (key, value) in extra.as_object().expect("object") {
        rule[key] = value.clone();
    }
    rule
}

fn valid(standard: &Value) -> Result {
    standards::validate(&json!([standard]), &[], &[])
}

#[test]
fn a_rule_declares_match_severity_and_message() {
    valid(&rule(json!({}))).expect("valid rule");
    valid(&rule(
        json!({"level": "check", "summary": "One HTTP client"}),
    ))
    .expect("check level");
    let required = json!({"id": "license", "severity": "warn", "message": "Add the SPDX header",
        "match": {"files": ["*.rs"], "require": "^// SPDX-License-Identifier:"}});
    valid(&required).expect("require rule");
    let protected = json!({"id": "migrations", "severity": "error", "message": "Migrations are append-only",
        "match": {"files": ["db/migrations/**"]}});
    valid(&protected).expect("protected path");
    assert_eq!(
        standards::level(&json!({}), &rule(json!({}))),
        "check",
        "a rule is checked without saying so"
    );
}

#[test]
fn a_rule_is_refused_when_incomplete_or_mixed() {
    let refused = |standard: Value, part: &str| {
        let error = valid(&standard).expect_err("refused");
        assert!(error.contains(part), "{error}");
    };
    let mut no_severity = rule(json!({}));
    no_severity
        .as_object_mut()
        .expect("object")
        .remove("severity");
    refused(no_severity, "severity info, warn or error");
    refused(
        rule(json!({"severity": "fatal"})),
        "severity info, warn or error",
    );
    let mut no_message = rule(json!({}));
    no_message
        .as_object_mut()
        .expect("object")
        .remove("message");
    refused(no_message, "message");
    refused(
        rule(json!({"level": "review"})),
        "judgement is a review standard",
    );
    refused(rule(json!({"anchor": "semver"})), "takes no anchor");
    refused(
        rule(json!({"match": {"forbid": "(unclosed"}})),
        "not a valid pattern",
    );
    refused(
        rule(json!({"match": {"forbid": "a", "require": "b"}})),
        "not both",
    );
    refused(rule(json!({"match": {}})), "needs files, forbid or require");
    refused(rule(json!({"match": {"files": ["/etc/*"]}})), "match.files");
    refused(rule(json!({"match": {"files": ["../x/*"]}})), "match.files");
    refused(
        rule(json!({"match": {"files": ["{src/a,lib}/*.ts"]}})),
        "braces hold no",
    );
    refused(rule(json!({"match": {"files": ["src/"]}})), "folder/**");
    refused(
        rule(json!({"match": {"require": "a", "lines": "all"}})),
        "forbid only",
    );
    refused(
        json!({"id": "plain", "file": "STYLE.md", "severity": "warn"}),
        "belong to a rule",
    );
}

#[test]
fn files_patterns_keep_single_stars_within_a_folder() {
    assert!(selects("*.ts", "web/src/app.ts"));
    assert!(selects("web/**/*.ts", "web/app.ts"));
    assert!(selects("web/**/*.ts", "web/src/deep/app.ts"));
    assert!(!selects("web/*.ts", "web/src/app.ts"));
    assert!(selects("db/migrations/**", "db/migrations/001.sql"));
    assert!(!selects("db/migrations/**", "db/seed.sql"));
    assert!(selects("src/*.{ts,tsx}", "src/view.tsx"));
    assert!(selects("./src/?.rs", "src/a.rs"));
}

#[test]
fn a_forbidden_pattern_finds_only_the_lines_a_change_adds() {
    let rule = rule(json!({}));
    let content = "import x from 'axios'\nconst a = 1\nimport y from \"axios\"\n";
    let verdict = verdict(&rule, "web/a.ts", Some(content), Some(&[3])).expect("finding");
    assert_eq!(
        verdict,
        json!({"standard": "no-axios", "severity": "error", "file": "web/a.ts",
            "findings": [{"rule": "no-axios", "message": "Use the shared client", "line": 3}]})
    );
    assert!(verdict_is_none(&rule, content, Some(&[2])));
    let new_file = super::verdict(&rule, "web/a.ts", Some(content), None).expect("all lines");
    assert_eq!(new_file["findings"].as_array().map(Vec::len), Some(2));
    let all = json!({"id": "no-axios", "severity": "warn", "message": "m",
        "match": {"forbid": "axios", "lines": "all"}});
    let whole = super::verdict(&all, "web/a.ts", Some(content), Some(&[2])).expect("lines all");
    assert_eq!(whole["findings"].as_array().map(Vec::len), Some(2));
    assert!(
        super::verdict(&rule, "web/a.ts", None, Some(&[])).is_none(),
        "a deletion adds no line"
    );
}

fn verdict_is_none(rule: &Value, content: &str, added: Option<&[usize]>) -> bool {
    verdict(rule, "web/a.ts", Some(content), added).is_none()
}

#[test]
fn a_required_pattern_reads_the_whole_file() {
    let rule = json!({"id": "license", "severity": "warn", "message": "Add the header",
        "match": {"files": ["*.rs"], "require": "^// SPDX-License-Identifier:"}});
    assert!(
        verdict(
            &rule,
            "a.rs",
            Some("fn main() {}\n// SPDX-License-Identifier: MIT\n"),
            Some(&[1])
        )
        .is_none()
    );
    let missing =
        verdict(&rule, "a.rs", Some("fn main() {}\n"), Some(&[1])).expect("missing header");
    assert_eq!(
        missing["findings"],
        json!([{"rule": "license", "message": "Add the header"}])
    );
    assert!(!reads_added(&rule));
    let crlf = "// SPDX-License-Identifier: MIT\r\nfn main() {}\r\n";
    let anchored = json!({"id": "license", "severity": "warn", "message": "m",
        "match": {"require": "^// SPDX-License-Identifier: MIT$"}});
    assert!(
        verdict(&anchored, "a.rs", Some(crlf), None).is_none(),
        "CRLF line ends"
    );
}

#[test]
fn a_rule_without_a_pattern_finds_any_change_to_its_files() {
    let rule = json!({"id": "migrations", "severity": "error", "message": "Append a new migration",
        "match": {"files": ["db/migrations/**"]}});
    let settings = json!({"standards": [rule]});
    assert!(applies(&settings, &rule, "db/migrations/001.sql"));
    assert!(!applies(&settings, &rule, "db/seed.sql"));
    assert!(
        verdict(&rule, "db/migrations/001.sql", None, Some(&[])).is_some(),
        "a deletion is a change"
    );
}

#[test]
fn findings_are_bounded_and_counted() {
    let rule =
        json!({"id": "no-dbg", "severity": "info", "message": "m", "match": {"forbid": "dbg!"}});
    let content = "dbg!(x);\n".repeat(25);
    let verdict = verdict(&rule, "a.rs", Some(&content), None).expect("findings");
    assert_eq!(verdict["findings"].as_array().map(Vec::len), Some(20));
    assert_eq!(verdict["more"], 5);
    assert!(!fails(&[verdict]));
}

#[test]
fn a_rule_selects_files_by_scope_and_never_reads_secrets() {
    let rule = json!({"id": "no-dbg", "severity": "error", "message": "m",
        "scope": {"paths": ["engine/"]}, "match": {"forbid": "dbg!"}});
    let settings = json!({"standards": [rule]});
    assert!(applies(&settings, &rule, "engine/src/a.rs"));
    assert!(!applies(&settings, &rule, "platform/src/a.rs"));
    assert!(!applies(&settings, &rule, "engine/.env"));
    assert_eq!(declared(&settings).len(), 1);
    let off = json!({"standards": [rule], "routing": {"standardChecks": false}});
    assert!(declared(&off).is_empty());
}

/// The segment walk before it was memoized: the reference its results must equal.
fn reference_segments(globs: &[&str], parts: &[&str]) -> bool {
    match globs.split_first() {
        None => parts.is_empty(),
        Some((&"**", rest)) => {
            (0..=parts.len()).any(|skip| reference_segments(rest, &parts[skip..]))
        }
        Some((glob, rest)) => parts
            .split_first()
            .is_some_and(|(part, others)| segment(glob, part) && reference_segments(rest, others)),
    }
}

#[test]
fn file_selection_agrees_with_its_reference_on_generated_paths() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let globs = ["**", "*", "a", "b?", "{a,b}", "*.ts"];
    let parts = ["a", "b", "ab", "x.ts", "bb"];
    for _ in 0..20_000 {
        let glob: Vec<&str> = (0..next(6)).map(|_| globs[next(globs.len())]).collect();
        let path: Vec<&str> = (0..next(7)).map(|_| parts[next(parts.len())]).collect();
        assert_eq!(
            segments(&glob, &path),
            reference_segments(&glob, &path),
            "{glob:?} against {path:?}"
        );
    }
}

#[test]
fn many_double_stars_select_a_deep_path_at_once() {
    let glob = format!("{}never.ts", "**/".repeat(40));
    let path = "a/".repeat(200) + "x.ts";
    assert!(!selects(&glob, &path));
    assert!(selects(&format!("{}x.ts", "**/".repeat(40)), &path));
    let stars = format!("{}*b", "*a".repeat(63));
    assert!(!selects(&stars, &"a".repeat(255)));
}
