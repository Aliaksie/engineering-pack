use super::*;

#[test]
fn only_a_complete_bounded_result_is_worth_a_further_lookup() {
    let row = json!({"path": "src/a.rs", "line": 3, "excerpt": "a()"});
    let result = |complete: bool, rows: Vec<Value>| json!({"route": {"answeredBy": "intelligence", "complete": complete}, "results": rows, "continuation": null});
    assert!(answerable(&result(true, vec![row.clone()])));
    assert!(!answerable(&result(false, vec![row.clone()])));
    assert!(!answerable(&result(true, vec![])));
    assert!(!answerable(&result(true, vec![row; ROWS + 1])));
}

#[test]
fn a_lookup_prompt_names_one_question_and_one_code_name() {
    let eval = "A teammate wants to change the signature of `DiscountPolicy.applyDiscount` in this\nrepository and asked which methods call it directly.\n\nWrite the answer to `ANSWER.md` at the repository root, one caller per line, as\n`<path from the repository root>#<method name>`, for example\n`src/main/java/com/acme/billing/Example.java#run`. Do not change any other file.";
    assert_eq!(
        question(eval),
        Some(("callers", "DiscountPolicy.applyDiscount".into()))
    );
    for (prompt, expected) in [
        (
            "Who calls prompt::request?",
            Some(("callers", "prompt::request")),
        ),
        (
            "who calls `apply_discount()`",
            Some(("callers", "apply_discount")),
        ),
        (
            "Where is applyDiscount defined?",
            Some(("declaration", "applyDiscount")),
        ),
        (
            "Which files use `AdrSlug`, apart from the file that declares it?",
            None,
        ),
        ("Where is `Checkout` defined and where is it used?", None),
        (
            "Where is `Checkout` declared?",
            Some(("declaration", "Checkout")),
        ),
        (
            "Which methods call `Policy.apply`?",
            Some(("callers", "Policy.apply")),
        ),
        ("Who calls Order#total?", Some(("callers", "Order#total"))),
        ("Who calls the code in `orders.py`?", None),
        // A word in a sentence is not a symbol; neither is a file or a version.
        ("Who calls Checkout?", None),
        ("Who calls the code in src/order.js?", None),
        ("Where is v2.3 defined?", None),
        // Both questions, neither, or two names ask nothing.
        ("Where is `run` defined and who calls it?", None),
        ("Where is `run` used?", None),
        ("Who calls `run` or `start`?", None),
    ] {
        assert_eq!(
            question(prompt),
            expected.map(|(ask, name)| (ask, name.to_string())),
            "{prompt}"
        );
    }
}

#[test]
fn decision_key_and_mention_prompts_name_their_question() {
    for (prompt, expected) in [
        (
            "Which architecture decision record is the current decision on how an ADR is uniquely identified?",
            Some(("decisions", "*")),
        ),
        (
            "Which ADRs govern the React code?",
            Some(("decisions", "*")),
        ),
        ("What did we decide about caching?", None),
        (
            "Which ADR decides the cache policy?",
            Some(("decisions", "*")),
        ),
        (
            "Which file models an ADR's status in the core package?",
            None,
        ),
        (
            "Where is `compilerOptions.strict` set?",
            Some(("key", "compilerOptions.strict")),
        ),
        (
            "Which file configures jobs.build.runs-on?",
            Some(("key", "jobs.build.runs-on")),
        ),
        ("Where is config.json set?", None),
        (
            "Which docs mention `AdrSlug`?",
            Some(("mentions", "AdrSlug")),
        ),
        (
            "Which documents link to src/hono.ts?",
            Some(("mentions", "src/hono.ts")),
        ),
        // A document question without a name, or with two, asks nothing.
        (
            "Which documentation page explains how to configure connection pool limits?",
            None,
        ),
        ("Which docs mention `a_b` and `c_d`?", None),
        // A symbol question keeps its meaning beside document words.
        (
            "Where is `parseArgs` defined in the docs?",
            Some(("declaration", "parseArgs")),
        ),
    ] {
        assert_eq!(
            question(prompt),
            expected.map(|(ask, name)| (ask, name.to_string())),
            "{prompt}"
        );
    }
}

#[test]
fn decisions_and_keys_answer_with_status_and_value() {
    let decisions: Vec<Value> = (0..12)
        .map(|n| json!({"path": format!("docs/adr/{n}.md"), "line": 1, "kind": "md:decision", "name": format!("Use {n}"), "target": "accepted", "excerpt": "# Use"}))
        .collect();
    let answer = answered("decisions", "*", &result(decisions.clone(), None), None).unwrap();
    assert_eq!(answer["rows"][0], "docs/adr/0.md:1: Use 0 [accepted]");
    assert_eq!(answer["rows"].as_array().unwrap().len(), 12);
    let many: Vec<Value> = decisions
        .iter()
        .cycle()
        .take(DECISION_ROWS + 1)
        .cloned()
        .collect();
    assert_eq!(
        answered("decisions", "*", &result(many, None), None),
        Err("too-many-rows")
    );
    // Records under test or fixture directories are test data: left out, and counted.
    let fixtures: Vec<Value> = (0..DECISION_ROWS)
        .map(|n| {
            let directory = ["packages/core/integration-tests/p/docs/adr", "tests/fixtures/adr", "src/__tests__/adr"][n % 3];
            json!({"path": format!("{directory}/{n}.md"), "line": 1, "kind": "md:decision", "name": format!("Fixture {n}"), "target": "accepted"})
        })
        .chain(decisions.iter().cloned())
        .collect();
    let answer = answered("decisions", "*", &result(fixtures, None), None).unwrap();
    assert_eq!(answer["rows"].as_array().unwrap().len(), 12);
    assert_eq!(
        answer["leftOut"],
        "24 records under test or fixture directories"
    );
    assert!(
        answered("decisions", "*", &result(decisions.clone(), None), None)
            .unwrap()
            .get("leftOut")
            .is_none()
    );
    assert!(!under_tests("docs/adr/testing-strategy.md"));
    assert!(!under_tests("tests.md"));
    assert!(under_tests("Tests/adr/x.md"));
    let key = json!({"path": "tsconfig.json", "line": 8, "kind": "config:key", "name": "compilerOptions.strict", "target": "true", "excerpt": "\"strict\": true,", "container": {"name": "compilerOptions"}});
    assert_eq!(
        answered("key", "strict", &result(vec![key], None), None).unwrap()["rows"][0],
        "tsconfig.json:8 in compilerOptions: compilerOptions.strict: \"strict\": true,"
    );
    // Symbol answers keep their row bound.
    let rows = vec![row("docs/a.md", 1, Some("Use")); ROWS + 1];
    assert_eq!(
        answered("mentions", "x", &result(rows, None), None),
        Err("too-many-rows")
    );
}

#[test]
fn pasted_material_does_not_name_the_lookup() {
    let prompt = "Who calls `apply`?\n\nlog: `retry_once` failed, see `Worker.run`";
    assert_eq!(question(prompt), Some(("callers", "apply".into())));
}

fn row(path: &str, line: u64, container: Option<&str>) -> Value {
    let mut row = json!({"path": path, "line": line, "excerpt": "  x = policy.apply(1);  "});
    if let Some(name) = container {
        row["container"] = json!({"name": name});
    }
    row
}

fn result(rows: Vec<Value>, qualifier: Option<&str>) -> Value {
    let mut route = json!({"answeredBy": "intelligence", "complete": true, "scopes": ["."]});
    if let Some(qualifier) = qualifier {
        route["qualifier"] = json!(qualifier);
    }
    json!({"results": rows, "continuation": null, "route": route})
}

#[test]
fn callers_answer_only_for_one_declaration_named_by_the_qualifier() {
    let callers = result(
        vec![row("src/Checkout.java", 14, Some("finish"))],
        Some("Policy"),
    );
    let one = result(vec![row("src/Policy.java", 5, None)], Some("Policy"));
    let answer = answered("callers", "Policy.apply", &callers, Some(&one)).unwrap();
    assert_eq!(
        answer["rows"],
        json!(["src/Checkout.java:14 in finish: x = policy.apply(1);"])
    );
    assert_eq!(answer["question"], "callers Policy.apply");
    // Two declarations: the rows may call either one.
    let two = result(
        vec![
            row("src/Policy.java", 5, None),
            row("src/Other.java", 3, None),
        ],
        Some("Policy"),
    );
    assert_eq!(
        answered("callers", "Policy.apply", &callers, Some(&two)),
        Err("ambiguous-declaration")
    );
    // The one declaration lives elsewhere: the qualifier may name an outside type.
    let elsewhere = result(vec![row("src/Other.java", 3, None)], Some("Policy"));
    assert_eq!(
        answered("callers", "Policy.apply", &callers, Some(&elsewhere)),
        Err("qualifier-unresolved")
    );
    assert_eq!(
        answered("callers", "Policy.apply", &callers, None),
        Err("declaration-unresolved")
    );
    // A name the index declares nowhere, such as a library method, has no target to cite.
    assert_eq!(
        answered(
            "callers",
            "Policy.apply",
            &callers,
            Some(&result(vec![], None))
        ),
        Err("declaration-unresolved")
    );
    // A Rust module path names its file or its folder's mod.rs.
    let unqualified = result(
        vec![row("a/b.rs", 1, None)],
        Some("engine::delivery::prompt"),
    );
    let module = result(vec![row("src/prompt/mod.rs", 9, None)], None);
    assert!(answered("callers", "prompt::request", &unqualified, Some(&module)).is_ok());
}

#[test]
fn answers_state_what_their_rows_rest_on() {
    let kind = |mut row: Value, kind: &str| {
        row["kind"] = json!(kind);
        row
    };
    let declaration = result(
        vec![kind(
            row("src/Policy.java", 5, None),
            "java:declares-method",
        )],
        None,
    );
    let callers = result(
        vec![kind(
            row("src/A.java", 1, Some("run")),
            "java:invokes-syntax",
        )],
        None,
    );
    let parsed = answered("declaration", "apply", &declaration, None).unwrap();
    assert_eq!(
        (&parsed["basis"], &parsed["use"]),
        (&json!("parsed"), &json!(USE))
    );
    let named = usages("apply", false, &callers, Some(&declaration)).unwrap();
    assert_eq!(named["basis"], "name");
    assert!(named["use"].as_str().unwrap().ends_with(BY_NAME));
    assert_eq!(
        named["rows"],
        json!(["src/A.java:1 in run: x = policy.apply(1);"])
    );
    // Only a mixed answer marks its name rows; a row of unknown kind is one of them.
    let mentions = result(
        vec![
            kind(row("docs/a.md", 2, None), "md:link"),
            kind(row("docs/a.md", 4, None), "md:mention"),
            row("docs/b.md", 1, None),
        ],
        None,
    );
    let mixed = answered("mentions", "apply", &mentions, None).unwrap();
    assert_eq!(mixed["basis"], "mixed");
    assert_eq!(
        mixed["rows"],
        json!([
            "docs/a.md:2: x = policy.apply(1);",
            "docs/a.md:4: x = policy.apply(1); [by name]",
            "docs/b.md:1: x = policy.apply(1); [by name]"
        ])
    );
}

#[test]
fn a_reference_is_never_shown_as_a_call() {
    // Two same-named methods and an unresolved receiver: each call site is real syntax, its
    // target a name match; a method reference stays a reference beside the calls.
    let kind = |mut row: Value, kind: &str| {
        row["kind"] = json!(kind);
        row
    };
    let mut reference = kind(row("src/C.java", 4, Some("go")), "java:references-syntax");
    reference["excerpt"] = json!("Runnable r = a::ping;");
    let callers = result(
        vec![
            kind(row("src/C.java", 3, Some("go")), "java:invokes-syntax"),
            reference,
        ],
        None,
    );
    let one = result(
        vec![kind(row("src/A.java", 2, None), "java:declares-method")],
        None,
    );
    let answer = usages("ping", false, &callers, Some(&one)).unwrap();
    assert_eq!(
        answer["rows"],
        json!([
            "src/C.java:3 in go: x = policy.apply(1);",
            "src/C.java:4 in go: Runnable r = a::ping; [reference]"
        ])
    );
    assert_eq!(answer["basis"], "name");
    assert!(answer["use"].as_str().unwrap().ends_with(BY_NAME));
    let two = result(
        vec![
            kind(row("src/A.java", 2, None), "java:declares-method"),
            kind(row("src/B.java", 2, None), "java:declares-method"),
        ],
        None,
    );
    assert_eq!(
        usages("ping", false, &callers, Some(&two)),
        Err("ambiguous-declaration")
    );
}

#[test]
fn incomplete_or_oversized_answers_abstain() {
    let one = result(vec![row("src/Policy.java", 5, None)], None);
    let callers = result(vec![row("src/A.java", 1, None)], None);
    assert!(answered("callers", "apply", &callers, Some(&one)).is_ok());
    let mut partial = callers.clone();
    partial["route"]["complete"] = json!(false);
    let mut literal = callers.clone();
    literal["route"]["answeredBy"] = json!("locate");
    // A literal search's own result has matches, not indexed rows.
    let searched = json!({"route": {"answeredBy": "locate", "complete": false}, "matches": []});
    let mut gaps = callers.clone();
    gaps["route"]["answeredBy"] = json!("intelligence+locate");
    gaps["gapSearch"] = json!({"matches": [{"path": "web/a.js", "line": 2}]});
    let mut paged = callers.clone();
    paged["continuation"] = json!({"after": "0".repeat(64)});
    let empty = result(vec![], None);
    let many = result(
        (0..=ROWS as u64)
            .map(|n| row("src/A.java", n + 1, None))
            .collect(),
        None,
    );
    for (case, reason) in [
        (&partial, "coverage-incomplete"),
        (&literal, "not-indexed"),
        (&searched, "not-indexed"),
        (&gaps, "gaps-matched"),
        (&paged, "too-many-rows"),
        (&empty, "no-rows"),
        (&many, "too-many-rows"),
    ] {
        assert_eq!(
            answered("callers", "apply", case, Some(&one)),
            Err(reason),
            "{reason}"
        );
        assert!(WITHHELD.contains(&reason));
    }
    let mut clean_gaps = gaps.clone();
    clean_gaps["gapSearch"] = json!({"matches": []});
    assert!(answered("callers", "apply", &clean_gaps, Some(&one)).is_ok());
    let mut long = row("src/A.java", 1, Some("run"));
    long["excerpt"] = json!("y".repeat(400));
    let rows = (0..ROWS).map(|_| long.clone()).collect();
    assert_eq!(
        answered("callers", "apply", &result(rows, None), Some(&one)),
        Err("over-budget")
    );
}

#[test]
fn declarations_keep_the_rows_the_qualifier_names() {
    let both = result(
        vec![
            row("src/Policy.java", 5, None),
            row("src/Other.java", 3, None),
        ],
        Some("Policy"),
    );
    let answer = answered("declaration", "Policy.apply", &both, None).unwrap();
    assert_eq!(answer["rows"].as_array().unwrap().len(), 1);
    let none = result(vec![row("src/Other.java", 3, None)], Some("Policy"));
    assert_eq!(
        answered("declaration", "Policy.apply", &none, None),
        Err("qualifier-unresolved")
    );
    assert!(
        answered(
            "declaration",
            "apply",
            &result(vec![row("a.rs", 1, None)], None),
            None
        )
        .is_ok()
    );
}

#[test]
fn a_search_names_one_literal_identifier() {
    let grep = |pattern| searched(Some(pattern), None);
    assert_eq!(grep("applyDiscount"), Some("applyDiscount".into()));
    assert_eq!(grep("\\bapply_discount\\b"), Some("apply_discount".into()));
    assert_eq!(grep("applyDiscount\\("), Some("applyDiscount".into()));
    assert_eq!(grep("Policy.apply"), Some("Policy.apply".into()));
    assert_eq!(grep("crate::route"), Some("crate::route".into()));
    for regex in [
        "apply.*Discount",
        "foo|bar",
        "ab",
        "config.json",
        "x y",
        "^main",
    ] {
        assert_eq!(grep(regex), None, "{regex}");
    }
    let shell = |command| searched(None, Some(command));
    assert_eq!(
        shell("rg -n applyDiscount src"),
        Some("applyDiscount".into())
    );
    assert_eq!(
        shell("cd app && rg -n 'applyDiscount' -g '*.java' | head -20"),
        Some("applyDiscount".into())
    );
    assert_eq!(
        shell("grep -rn --include=*.py apply_rate ."),
        Some("apply_rate".into())
    );
    assert_eq!(
        shell("git grep -n -e TaxRate -- src"),
        Some("TaxRate".into())
    );
    assert_eq!(
        shell("rg -A 3 -t java applyDiscount"),
        Some("applyDiscount".into())
    );
    assert_eq!(
        shell("grep -r applyDiscount src"),
        Some("applyDiscount".into()),
        "grep -r takes no value"
    );
    for none in [
        "rg -v applyDiscount",
        "grep -rv applyDiscount .",
        "rg -e one -e two",
        "rg -f patterns.txt",
        "rg 'apply.*'",
        "rg applyDiscount && grep total src",
        "cat a.txt",
        "rg 'unterminated",
        "ls | wc -l",
        "copilot --help | grep -iA3 \"model\"",
        "cargo tree | rg serde_json",
        "git log --oneline | grep -e applyDiscount",
    ] {
        assert_eq!(shell(none), None, "{none}");
    }
    assert_eq!(
        shell("git ls-files | rg applyDiscount src"),
        Some("applyDiscount".into()),
        "a piped search with a file operand still reads the repository"
    );
    assert_eq!(
        shell("false || rg applyDiscount"),
        Some("applyDiscount".into()),
        "`||` does not feed output"
    );
    assert_eq!(
        searched(Some(""), Some("rg -n applyDiscount")),
        Some("applyDiscount".into())
    );
    assert_eq!(searched(None, None), None);
}

#[test]
fn double_quotes_keep_a_backslash_the_way_bash_does() {
    let word = |command: &str| {
        shell::words(command).and_then(|words| words.into_iter().nth(1).map(|word| word.text))
    };
    assert_eq!(word(r#"grep "STANDARDS\b""#), Some(r"STANDARDS\b".into()));
    assert_eq!(word(r#"grep "one\|two""#), Some(r"one\|two".into()));
    assert_eq!(word(r#"grep "\$HOME""#), Some("$HOME".into()));
    assert_eq!(word(r#"grep "a\"b\\c\`d""#), Some(r#"a"b\c`d"#.into()));
    assert_eq!(word("grep \"one\\\ntwo\""), Some("onetwo".into()));
    assert_eq!(word(r"grep STANDARDS\b"), Some("STANDARDSb".into()));
    assert_eq!(word(r"grep 'STANDARDS\b'"), Some(r"STANDARDS\b".into()));
    assert_eq!(
        searched(None, Some(r#"grep -n "STANDARDS\b" AGENTS.md"#)),
        Some("STANDARDS".into())
    );
    assert_eq!(searched(None, Some(r#"grep -n "one\|two" src"#)), None);
}

#[test]
fn a_search_answer_names_the_declaration_and_its_callers() {
    let callers = result(
        vec![row("src/Checkout.java", 14, Some("finish"))],
        Some("Policy"),
    );
    let one = result(vec![row("src/Policy.java", 5, None)], Some("Policy"));
    let answer = usages("Policy.apply", false, &callers, Some(&one)).unwrap();
    assert!(
        answer["declaration"]
            .as_str()
            .unwrap()
            .starts_with("src/Policy.java:5")
    );
    assert_eq!(answer["rows"].as_array().unwrap().len(), 1);
    assert_eq!(answer["complete"], true);
    let two = result(
        vec![
            row("src/Policy.java", 5, None),
            row("src/Rule.java", 2, None),
        ],
        None,
    );
    assert_eq!(
        usages("apply", false, &callers, Some(&two)),
        Err("ambiguous-declaration")
    );
    assert_eq!(
        usages("apply", false, &callers, None),
        Err("declaration-unresolved")
    );
    let open = json!({"results": [row("a.rs", 1, None)], "continuation": null, "route": {"answeredBy": "locate", "complete": true}});
    assert_eq!(
        usages("apply", false, &open, Some(&one)),
        Err("not-indexed")
    );
}

#[test]
fn only_an_index_still_being_built_says_it_is_not_ready() {
    let routed = |reason: &str, detail: Value| {
        let mut found = result(vec![], None);
        found["route"]["answeredBy"] = json!("locate");
        found["route"]["reason"] = json!(reason);
        found["route"]["detail"] = detail;
        found
    };
    let pending = json!({"pending": {"count": 3, "paths": ["src/A.java"]}});
    let failed = json!({"failed": {"count": 3, "paths": ["src/A.java"]}});
    for (reason, detail) in [
        ("index-busy", Value::Null),
        ("inventory-incomplete", Value::Null),
        ("scope-gaps", pending.clone()),
        ("gaps-searched", pending),
    ] {
        assert_eq!(
            indexing(&routed(reason, detail)),
            Some(json!({"indexing": "not-ready"})),
            "{reason}"
        );
    }
    for (reason, detail) in [
        ("index-disabled", Value::Null),
        ("index-unavailable", json!("unsafe database companion")),
        ("scope-excluded", json!(["vendor"])),
        ("scope-gaps", failed.clone()),
        ("gaps-searched", failed),
        ("covered", Value::Null),
    ] {
        assert_eq!(indexing(&routed(reason, detail)), None, "{reason}");
    }
    assert_eq!(indexing(&json!({})), None);
    // A lookup whose own refresh deferred sources ran out of time; one held by another
    // refresh, or waiting on sources no refresh of its own reached, is not ready.
    let mut deferred = routed("gaps-searched", json!({"pending": {"count": 2}}));
    deferred["refresh"] = json!({"changed": 1, "deferred": 2, "wallTimeMs": 200});
    assert_eq!(waiting(&deferred), Some("over-time"));
    deferred["refresh"]["deferred"] = json!(0);
    assert_eq!(waiting(&deferred), Some("index-not-ready"));
    assert_eq!(
        waiting(&routed("index-busy", Value::Null)),
        Some("index-not-ready")
    );
    assert_eq!(waiting(&routed("covered", Value::Null)), None);
}

#[test]
fn a_search_no_lookup_answers_says_why() {
    let shell = |command| search(None, Some(command));
    let skipped = |reason| Search::Skipped(reason);
    assert_eq!(
        search(Some("apply.*Discount"), None),
        skipped("not-identifier")
    );
    assert_eq!(shell("rg 'apply.*'"), skipped("not-identifier"));
    assert_eq!(shell("grep -rn 'x y' src"), skipped("not-identifier"));
    for not_code in [
        "ls | wc -l | grep applyDiscount",
        "cargo tree | rg serde_json",
        "git log --oneline | grep -e applyDiscount",
        "rg --files | grep applyDiscount",
        "ps aux | grep node",
    ] {
        assert_eq!(shell(not_code), skipped("not-code"), "{not_code}");
    }
    for unsupported in [
        "npx rg applyDiscount",
        "find . -name '*.java' | xargs grep -n applyDiscount",
        "env -i rg applyDiscount",
        "env -S 'rg applyDiscount'",
        "sudo -s rg applyDiscount",
        "command -p rg applyDiscount",
        "PATH=/opt/bin rg applyDiscount",
        "RIPGREP_CONFIG_PATH=x.rc rg applyDiscount",
        "GIT_DIR=../other/.git git grep applyDiscount",
        "git --git-dir=../other/.git grep applyDiscount",
        "git -c grep.patternType=perl grep applyDiscount",
        "rg \"$NAME\" src",
        "rg $NAME src",
        "bash -c 'rg \"$1\"' _ applyDiscount",
        "/usr/bin/grep -rn applyDiscount .",
        "egrep -rn applyDiscount .",
        "rg applyDiscount && sudo -s grep total src",
        "rg -v applyDiscount",
        "rg -f patterns.txt",
        "rg -e one -e two",
        "rg -A",
        "rg 'unterminated",
    ] {
        assert_eq!(
            shell(unsupported),
            skipped("unsupported-form"),
            "{unsupported}"
        );
    }
    for none in [
        "cat a.txt",
        "rg --files src",
        "git log --grep applyDiscount",
        "git commit -m 'fix grep parsing'",
        "echo 'unterminated",
        "cargo test grep_words",
        "command -v rg",
        "sudo -l rg",
        "bash -c \"$SEARCH\"",
        "$GREP applyDiscount src",
        "bash script.sh rg",
        "pwsh -File search.ps1",
        "env",
    ] {
        assert_eq!(shell(none), Search::None, "{none}");
    }
    assert_eq!(search(None, None), Search::None);
    assert_eq!(
        shell("rg -n applyDiscount src"),
        Search::Name("applyDiscount".into())
    );
}

#[test]
fn a_shell_search_says_where_it_reads() {
    let places = |command| search_places(command);
    let at = |paths: &[&str]| Some(paths.iter().map(|p| p.to_string()).collect::<Vec<_>>());
    assert_eq!(places("rg -n applyDiscount"), at(&["."]));
    assert_eq!(places("rg -n applyDiscount src lib"), at(&["src", "lib"]));
    assert_eq!(places("grep -rn applyDiscount -- src"), at(&["src"]));
    assert_eq!(places("rg -e applyDiscount src"), at(&["src"]));
    assert_eq!(places("git grep applyDiscount"), at(&["."]));
    assert_eq!(
        places("cd ../sibling && rg -n applyDiscount"),
        at(&["../sibling"])
    );
    assert_eq!(
        places("cd ../sibling; cd 'my src' && rg applyDiscount main tests/"),
        at(&["../sibling/my src/main", "../sibling/my src/tests/"])
    );
    assert_eq!(
        places("cd /tmp/x && rg applyDiscount /work/a"),
        at(&["/work/a"])
    );
    assert_eq!(places("cd /tmp/x && rg applyDiscount"), at(&["/tmp/x"]));
    for unknown in [
        "cd && rg applyDiscount",
        "cd - && rg applyDiscount",
        "cd ~/work && rg applyDiscount",
        "cd $OTHER && rg applyDiscount",
        "rg applyDiscount ~/work",
        "rg applyDiscount \"$DIR\"",
        "rg -v applyDiscount",
        "cat a.txt",
    ] {
        assert_eq!(places(unknown), None, "{unknown}");
    }
    // A search's meaning does not depend on where it reads.
    assert_eq!(
        search(None, Some("cd ../sibling && rg -n applyDiscount")),
        Search::Name("applyDiscount".into())
    );
}

/// `text` as one single-quoted shell word.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[test]
fn a_wrapped_search_reads_as_the_plain_one() {
    let read = |command| (search(None, Some(command)), search_places(command));
    let name = || Search::Name("applyDiscount".into());
    let at = |paths: &[&str]| Some(paths.iter().map(|p| p.to_string()).collect::<Vec<_>>());
    for (wrapped, places) in [
        ("sudo rg applyDiscount src", at(&["src"])),
        ("sudo -u root -E rg applyDiscount src", at(&["src"])),
        ("sudo --user=root rg applyDiscount src", at(&["src"])),
        ("sudo -D lib rg applyDiscount src", at(&["lib/src"])),
        ("doas -u root grep -rn applyDiscount .", at(&["."])),
        ("env LC_ALL=C grep -rn applyDiscount .", at(&["."])),
        ("env -u PAGER -- rg applyDiscount", at(&["."])),
        ("env -C ../sibling rg applyDiscount", at(&["../sibling"])),
        (
            "env --chdir=../sibling rg applyDiscount",
            at(&["../sibling"]),
        ),
        ("env -C a -C b rg applyDiscount", at(&["a/b"])),
        ("sudo -Dlib -uroot rg applyDiscount src", at(&["lib/src"])),
        ("LC_ALL=C grep -rn applyDiscount .", at(&["."])),
        ("A=1 B='two words' rg applyDiscount src", at(&["src"])),
        ("time rg applyDiscount", at(&["."])),
        ("time -p rg applyDiscount src", at(&["src"])),
        ("nice -n 5 rg applyDiscount", at(&["."])),
        ("nice -10 rg applyDiscount", at(&["."])),
        ("nohup rg applyDiscount", at(&["."])),
        ("timeout 5 rg applyDiscount", at(&["."])),
        (
            "timeout -s KILL --kill-after=2 5s rg applyDiscount",
            at(&["."]),
        ),
        ("command rg applyDiscount", at(&["."])),
        ("exec rg applyDiscount src", at(&["src"])),
        ("sudo env LC_ALL=C time rg applyDiscount src", at(&["src"])),
        ("git -C ../other grep applyDiscount", at(&["../other"])),
        (
            "git -C a -C b grep -n applyDiscount -- src",
            at(&["a/b/src"]),
        ),
        ("git --no-pager grep applyDiscount", at(&["."])),
        ("git -c color.ui=never grep applyDiscount", at(&["."])),
        ("bash -c 'rg applyDiscount src'", at(&["src"])),
        ("sh -lc \"grep -rn applyDiscount .\"", at(&["."])),
        (
            "/bin/bash -o pipefail -c 'cd lib && rg applyDiscount'",
            at(&["lib"]),
        ),
        (
            "cd app && bash -lc 'cd \"my src\" && rg applyDiscount'",
            at(&["app/my src"]),
        ),
        (
            "bash -c \"sudo bash -c 'rg applyDiscount src'\"",
            at(&["src"]),
        ),
        ("rg -n applyDiscount 'my src/main'", at(&["my src/main"])),
    ] {
        assert_eq!(read(wrapped), (name(), places), "{wrapped}");
    }
    // A pipe filter, an inverted match or another command's output stays unanswered.
    assert_eq!(read("sudo -v").0, Search::None);
    assert_eq!(
        read("ps aux | sudo grep applyDiscount").0,
        Search::Skipped("not-code")
    );
    assert_eq!(
        read("cat log | bash -c 'grep applyDiscount'").0,
        Search::Skipped("not-code")
    );
    assert_eq!(
        read("sudo rg -v applyDiscount").0,
        Search::Skipped("unsupported-form")
    );
    // A folder the shell expands leaves the places unknown, the name still read.
    assert_eq!(read("env -C \"$HOME/x\" rg applyDiscount"), (name(), None));
    assert_eq!(read("git -C ~/other grep applyDiscount"), (name(), None));
    // Shells within shells stop being read.
    let mut deep = "rg applyDiscount".to_string();
    for _ in 0..4 {
        deep = format!("bash -c {}", shell_quote(&deep));
    }
    assert_eq!(read(&deep).0, name(), "{deep}");
    let deeper = format!("bash -c {}", shell_quote(&deep));
    assert_eq!(
        read(&deeper).0,
        Search::Skipped("unsupported-form"),
        "{deeper}"
    );
}

#[test]
fn a_powershell_search_reads_its_pattern_and_paths() {
    let read = |command| (search(None, Some(command)), search_places(command));
    let name = |name: &str| Search::Name(name.into());
    let at = |paths: &[&str]| Some(paths.iter().map(|p| p.to_string()).collect::<Vec<_>>());
    for (command, places) in [
        (
            "Select-String -Pattern applyDiscount -Path src\\*.cs",
            at(&["src\\*.cs"]),
        ),
        ("sls applyDiscount src/a.cs", at(&["src/a.cs"])),
        (
            "Select-String applyDiscount -Path a.cs,b.cs",
            at(&["a.cs", "b.cs"]),
        ),
        (
            "Select-String -Path:'my src\\a.cs' -Pattern:applyDiscount",
            at(&["my src\\a.cs"]),
        ),
        (
            "select-string -patt applyDiscount -lit src -CaseSensitive",
            at(&["src"]),
        ),
        (
            "Set-Location app; Select-String applyDiscount -Path src",
            at(&["app/src"]),
        ),
        ("cd -Path app; sls applyDiscount *.cs", at(&["app/*.cs"])),
        (
            "pwsh -NoProfile -Command \"Select-String -Pattern 'applyDiscount' -Path src\"",
            at(&["src"]),
        ),
        (
            "powershell.exe -wd app -c \"sls applyDiscount src\"",
            at(&["app/src"]),
        ),
        ("Select-String applyDiscount -Path \"$HOME\\src\"", None),
    ] {
        assert_eq!(read(command), (name("applyDiscount"), places), "{command}");
    }
    // A regex by default, a literal string with -SimpleMatch.
    assert_eq!(
        read("sls '\\bapplyDiscount\\(' src").0,
        name("applyDiscount")
    );
    assert_eq!(
        read("sls '\\bapplyDiscount\\(' src -SimpleMatch").0,
        Search::Skipped("not-identifier")
    );
    assert_eq!(
        read("sls 'applyDiscount(' src -SimpleMatch").0,
        name("applyDiscount")
    );
    assert_eq!(
        read("sls 'Cart.total' src -SimpleMatch").0,
        name("Cart.total")
    );
    for (command, skipped) in [
        (
            "Get-ChildItem -Recurse | Select-String applyDiscount",
            "not-code",
        ),
        ("Select-String applyDiscount", "unsupported-form"),
        (
            "Select-String applyDiscount src -NotMatch",
            "unsupported-form",
        ),
        ("Select-String -Pattern one,two src", "unsupported-form"),
        ("Select-String $name src", "unsupported-form"),
        ("Select-String applyDiscount src -P x", "unsupported-form"),
        (
            "Select-String -Unknown applyDiscount src",
            "unsupported-form",
        ),
        ("Select-String 'apply.*' src", "not-identifier"),
    ] {
        assert_eq!(read(command).0, Search::Skipped(skipped), "{command}");
    }
    // Backquote escapes and doubled single quotes are PowerShell's, not Bash's.
    assert_eq!(
        read("Select-String applyDiscount -Path 'it''s\\a.cs'").1,
        at(&["it's\\a.cs"])
    );
}

#[test]
fn a_fixed_string_search_reads_its_pattern_literally() {
    let shell = |command| search(None, Some(command));
    let name = |name: &str| Search::Name(name.into());
    assert_eq!(shell("rg '\\bapplyDiscount\\b' src"), name("applyDiscount"));
    assert_eq!(
        shell("rg -F '\\bapplyDiscount\\b' src"),
        Search::Skipped("not-identifier")
    );
    assert_eq!(
        shell("grep -rnF 'applyDiscount\\(' ."),
        Search::Skipped("not-identifier")
    );
    assert_eq!(shell("grep -rnF 'applyDiscount(' ."), name("applyDiscount"));
    assert_eq!(
        shell("git grep --fixed-strings Cart.total"),
        name("Cart.total")
    );
}

#[test]
fn a_search_reads_where_its_shell_and_options_say() {
    let at = |paths: &[&str]| Some(paths.iter().map(|p| p.to_string()).collect::<Vec<_>>());
    let name = || Search::Name("applyDiscount".into());
    // A PowerShell tool keeps a Windows path's backslashes; Bash would drop them, so there the
    // place is unknown rather than a folder of this checkout.
    let windows = r"rg -n applyDiscount ..\sibling";
    assert_eq!(search_places_in(windows, true), at(&[r"..\sibling"]));
    assert_eq!(search_in(None, Some(windows), true), name());
    assert_eq!(search_places(windows), None);
    assert_eq!(search_places(r"cd ..\sibling; rg -n applyDiscount"), None);
    assert_eq!(
        search_places_in(r"cd ..\sibling; rg -n applyDiscount", true),
        at(&[r"..\sibling"])
    );
    // A value-taking option inside a cluster, or one Craft reads by name, is no pattern.
    for (command, places) in [
        ("rg -it java applyDiscount src", at(&["src"])),
        ("rg -nA 2 applyDiscount src", at(&["src"])),
        ("rg -nA2 applyDiscount src", at(&["src"])),
        ("rg --encoding utf8 applyDiscount", at(&["."])),
        ("rg --max-depth 3 applyDiscount", at(&["."])),
        ("grep -rn --include '*.java' applyDiscount .", at(&["."])),
        ("grep -rE applyDiscount .", at(&["."])),
    ] {
        assert_eq!(search(None, Some(command)), name(), "{command}");
        assert_eq!(search_places(command), places, "{command}");
    }
    // A subshell's or group's `cd` moves the search inside it; one that has closed, or that the
    // search runs after only when it failed, leaves the folder unknown.
    assert_eq!(
        search_places("(cd nested && rg -n applyDiscount .)"),
        at(&["nested"])
    );
    assert_eq!(
        search_places("{ cd lib; rg -n applyDiscount; }"),
        at(&["lib"])
    );
    assert_eq!(search_places("(cd nested); rg -n applyDiscount"), None);
    assert_eq!(search_places("cd lib || rg -n applyDiscount"), None);
    // A `$` the shell keeps is part of the pattern, not an expansion.
    assert_eq!(
        search(None, Some("rg \"^applyDiscount$\" src")),
        Search::Skipped("not-identifier")
    );
    assert_eq!(search_places("rg applyDiscount \"dir$\""), at(&["dir$"]));
    // PowerShell's `-Command` words lose their quoting once joined.
    assert_eq!(
        search(None, Some("pwsh -Command sls applyDiscount -Path 'my src'")),
        Search::Skipped("unsupported-form")
    );
    assert_eq!(
        search(None, Some("pwsh -Command sls applyDiscount -Path src")),
        name()
    );
}

#[test]
fn a_reading_keeps_what_each_search_of_a_command_looks_for() {
    let one = reading("rg -n computeTotal src", false);
    assert_eq!(one["search"], "name");
    assert_eq!(one["name"], "computeTotal");
    assert_eq!(one["places"], json!(["src"]));
    assert!(one.get("searches").is_none());
    // A search that names no code name keeps its pattern, so it can be told apart.
    let phrase = reading("grep -rn 'how totals add up' docs", false);
    assert_eq!(phrase["reason"], "not-identifier");
    assert_eq!(phrase["pattern"], "how totals add up");
    // A line of several searches answers none, and reads each of them on its own.
    let several = reading("rg -n computeTotal src; git log | grep total", false);
    assert_eq!(several["reason"], "unsupported-form");
    assert_eq!(several["searches"][0]["name"], "computeTotal");
    assert_eq!(several["searches"][1]["reason"], "not-code");
    assert_eq!(reading("ls -la", false), json!({"search": "none"}));
}

#[test]
fn an_output_redirection_is_no_place_a_search_reads() {
    let places = |command| search_places(command);
    let src = Some(vec!["src".to_string()]);
    for command in [
        "rg -n computeTotal src 2>/dev/null",
        "rg -n computeTotal src 2> /dev/null",
        "grep -rn computeTotal src >out.txt",
        "rg -n computeTotal src >> log 2>&1",
        "rg -n computeTotal src 2>&1 | head",
        "rg -n computeTotal &>/dev/null src",
        "rg -n computeTotal src >| out 2>&-",
    ] {
        assert_eq!(places(command), src, "{command}");
        assert_eq!(
            searched(None, Some(command)).as_deref(),
            Some("computeTotal")
        );
    }
    // A quoted `>` is part of a word, and a word ending in a digit is no descriptor.
    assert_eq!(
        search(None, Some("rg -n 'a>b' src")),
        Search::Skipped("not-identifier")
    );
    assert_eq!(
        places("rg -n computeTotal src2>x"),
        Some(vec!["src2".to_string()])
    );
}

#[test]
fn a_search_for_one_declaration_names_what_it_declares() {
    for (pattern, name) in [
        ("fn walk", "walk"),
        ("pub fn walk(", "walk"),
        (r"pub(crate) fn walk\(", "walk"),
        (r"pub\(crate\) fn walk", "walk"),
        (r"^\s*pub struct Event\b", "Event"),
        (r"struct\s+Options", "Options"),
        ("class Store<", "Store"),
        ("export const TAX_RATE", "TAX_RATE"),
        ("export default function render", "render"),
        ("async fn refresh", "refresh"),
        ("def extract", "extract"),
        (r"fn [[:space:]]*walk", "walk"),
    ] {
        assert_eq!(
            search(Some(pattern), None),
            Search::Declaration(name.to_string()),
            "{pattern}"
        );
    }
    // A declaration of any name, a guessed part of a name or a short name.
    for pattern in [
        "pub fn ",
        "^fn ",
        "fn .*stop",
        "impl Store for Cart",
        "fn go",
        "let x = 1",
    ] {
        assert_eq!(
            search(Some(pattern), None),
            Search::Skipped("not-identifier"),
            "{pattern}"
        );
    }
    // A fixed string reads its backslashes as written: no declaration.
    assert_eq!(
        search(None, Some(r"rg -F 'fn\s+walk' src")),
        Search::Skipped("not-identifier")
    );
    assert_eq!(
        search(None, Some("rg -nF 'pub fn walk(' src")),
        Search::Declaration("walk".to_string())
    );
}

#[test]
fn a_name_nothing_calls_is_answered_with_its_one_declaration() {
    let kind = |mut row: Value, kind: &str| {
        row["kind"] = json!(kind);
        row
    };
    let nobody = result(Vec::new(), None);
    let one = result(
        vec![kind(row("src/total.mjs", 4, None), "js:declares-const")],
        None,
    );
    let answer = usages("TAX_RATE", false, &nobody, Some(&one)).unwrap();
    assert_eq!(answer["question"], "declaration TAX_RATE");
    assert_eq!(answer["rows"].as_array().unwrap().len(), 1);
    assert_eq!(answer["uses"], UNCALLED);
    assert!(answer.get("declaration").is_none());
    assert!(declarations_help(&nobody));
    // No declaration, several, or none looked up: no answer, each with its reason.
    let none = result(Vec::new(), None);
    assert_eq!(
        usages("TAX_RATE", false, &nobody, Some(&none)),
        Err("no-rows")
    );
    let two = result(
        vec![
            kind(row("src/a.mjs", 1, None), "js:declares-const"),
            kind(row("src/b.mjs", 1, None), "js:declares-const"),
        ],
        None,
    );
    assert_eq!(
        usages("TAX_RATE", false, &nobody, Some(&two)),
        Err("ambiguous-declaration")
    );
    assert_eq!(usages("TAX_RATE", false, &nobody, None), Err("no-rows"));
    // A declaration the qualifier does not name is no answer either.
    let elsewhere = result(vec![row("src/Other.java", 2, None)], Some("Policy"));
    assert_eq!(
        usages(
            "Policy.RATE",
            false,
            &result(Vec::new(), Some("Policy")),
            Some(&elsewhere)
        ),
        Err("qualifier-unresolved")
    );
}

#[test]
fn a_search_for_a_declaration_is_answered_with_every_declaration() {
    let kind = |mut row: Value, kind: &str| {
        row["kind"] = json!(kind);
        row
    };
    let declares = |path: &str| kind(row(path, 3, None), "rust:declares-fn");
    let one = result(vec![declares("src/walk.rs")], None);
    let two = result(vec![declares("src/a.rs"), declares("src/b.rs")], None);
    let few = result(vec![row("src/main.rs", 9, Some("main"))], None);
    let many = result(
        (0..=ROWS as u64)
            .map(|line| row("src/main.rs", line + 1, Some("main")))
            .collect(),
        None,
    );
    // One declaration and callers that fit: the usual answer.
    let answer = usages("walk", true, &few, Some(&one)).unwrap();
    assert_eq!(answer["question"], "callers walk");
    assert!(answer["declaration"].is_string());
    // More callers than fit: the declaration, saying so.
    let answer = usages("walk", true, &many, Some(&one)).unwrap();
    assert_eq!(answer["question"], "declaration walk");
    assert_eq!(answer["callers"], MANY_CALLERS);
    // Several declarations: all of them, without callers.
    let answer = usages("walk", true, &few, Some(&two)).unwrap();
    assert_eq!(answer["question"], "declaration walk");
    assert_eq!(answer["rows"].as_array().unwrap().len(), 2);
    assert!(answer.get("callers").is_none());
    // Several declarations of a name nothing calls: all of them as well.
    let nobody = result(Vec::new(), None);
    let answer = usages("walk", true, &nobody, Some(&two)).unwrap();
    assert_eq!(answer["question"], "declaration walk");
    assert_eq!(answer["rows"].as_array().unwrap().len(), 2);
    // A search for the name itself still withholds both.
    assert_eq!(
        usages("walk", false, &many, Some(&one)),
        Err("too-many-rows")
    );
    assert_eq!(
        usages("walk", false, &few, Some(&two)),
        Err("ambiguous-declaration")
    );
    // More declarations than an answer holds, or an incomplete lookup: nothing.
    let crowd = result(
        (0..=ROWS)
            .map(|n| declares(&format!("src/m{n}.rs")))
            .collect(),
        None,
    );
    assert_eq!(
        usages("walk", true, &few, Some(&crowd)),
        Err("too-many-rows")
    );
    // The declarations answer on their own complete lookup, whatever the callers' coverage;
    // without that lookup there is no answer.
    let open = json!({"route": {"answeredBy": "intelligence", "complete": false}, "results": []});
    let answer = usages("walk", true, &open, Some(&one)).unwrap();
    assert_eq!(answer["question"], "declaration walk");
    assert!(answer.get("callers").is_none());
    assert_eq!(
        usages("walk", true, &open, None),
        Err("declaration-unresolved")
    );
}

#[test]
fn a_search_for_several_names_names_each_of_them() {
    let names = |list: &[(&str, bool)]| {
        Search::Names(
            list.iter()
                .map(|(name, declaration)| (name.to_string(), *declaration))
                .collect(),
        )
    };
    for (pattern, expected) in [
        (r"walk\|run", names(&[("walk", false), ("run", false)])),
        (
            "walk|run|stop",
            names(&[("walk", false), ("run", false), ("stop", false)]),
        ),
        (r"\b(walk|run)\b", names(&[("walk", false), ("run", false)])),
        (r"fn walk\|walk(", names(&[("walk", true)])),
        (
            r"pub fn walk\|fn rest",
            names(&[("walk", true), ("rest", true)]),
        ),
        (
            r"tool_use_id\|toolUseId",
            names(&[("tool_use_id", false), ("toolUseId", false)]),
        ),
    ] {
        let expected = match expected {
            Search::Names(list) if list.len() == 1 => Search::Declaration(list[0].0.clone()),
            other => other,
        };
        assert_eq!(search(Some(pattern), None), expected, "{pattern}");
    }
    // Five names, a phrase among names, a short name or an empty part: not names.
    for pattern in [
        "a1x|b2x|c3x|d4x|e5x",
        r"walk\|how it runs",
        "walk|go",
        "walk|",
    ] {
        assert_eq!(
            search(Some(pattern), None),
            Search::Skipped("not-identifier"),
            "{pattern}"
        );
    }
    // A fixed string's bar is a bar.
    assert_eq!(
        search(None, Some("rg -F 'walk|run' src")),
        Search::Skipped("not-identifier")
    );
}

#[test]
fn several_answers_come_together_as_far_as_they_fit() {
    let answer = |name: &str, bytes: usize| json!({"question": format!("callers {name}"), "rows": ["x".repeat(bytes)]});
    let together = several(
        vec![answer("walk", 10), answer("run", 10)],
        &[("stop".to_string(), "too-many-rows")],
    )
    .unwrap();
    assert_eq!(together["answers"].as_array().unwrap().len(), 2);
    assert_eq!(together["unanswered"], json!({"stop": "too-many-rows"}));
    assert!(together.get("leftOut").is_none());
    let crowded = several(
        vec![answer("walk", ANSWER_BYTES), answer("run", ANSWER_BYTES)],
        &[],
    )
    .unwrap();
    assert_eq!(crowded["answers"].as_array().unwrap().len(), 1);
    assert_eq!(crowded["leftOut"], json!(["callers run"]));
    assert_eq!(
        several(Vec::new(), &[("walk".to_string(), "no-rows")]),
        Err("no-rows")
    );
    assert_eq!(
        several(vec![answer("walk", SEVERAL_BYTES)], &[]),
        Err("over-budget")
    );
}

#[test]
fn a_line_of_several_searches_looks_for_each_of_their_names() {
    let names = |list: &[(&str, bool)]| {
        Search::Names(
            list.iter()
                .map(|(name, declaration)| (name.to_string(), *declaration))
                .collect(),
        )
    };
    assert_eq!(
        search(None, Some("rg -n walk src; rg -n 'fn run' lib")),
        names(&[("walk", false), ("run", true)])
    );
    assert_eq!(
        search_places("rg -n walk src; rg -n 'fn run' lib"),
        Some(vec!["src".to_string(), "lib".to_string()])
    );
    // Each search runs where the `cd`s before it leave the shell.
    assert_eq!(
        search_places("cd engine && rg -n walk src; grep -rn run ../lib"),
        Some(vec!["engine/src".to_string(), "engine/../lib".to_string()])
    );
    // One name across both, and a search for a phrase or of another command's output adds none.
    assert_eq!(
        search(None, Some("grep -rn walk src; grep -rn walk lib | head")),
        Search::Name("walk".to_string())
    );
    assert_eq!(
        search(
            None,
            Some("rg -n walk src; rg -n 'how it runs' docs; git log | grep walk")
        ),
        Search::Name("walk".to_string())
    );
    // A search of a form Craft does not read, no name at all, or more names than an answer
    // looks up: the line stays unread.
    for command in [
        "rg -n walk src; sudo -s rg -n run",
        "rg -n 'a b' src; rg -n 'c d' lib",
        "rg -n alpha a; rg -n bravo b; rg -n charlie c; rg -n delta d; rg -n echo e",
    ] {
        assert_eq!(
            search(None, Some(command)),
            Search::Skipped("unsupported-form"),
            "{command}"
        );
    }
}

#[test]
fn a_search_of_some_places_answers_for_them_alone() {
    let kind = |mut row: Value, kind: &str| {
        row["kind"] = json!(kind);
        row
    };
    let within = |rows: Vec<Value>, scopes: Value| {
        let mut found = result(rows, None);
        found["route"]["scopes"] = scopes;
        found
    };
    let declares = |path: &str| kind(row(path, 3, None), "rust:declares-fn");
    let two = result(vec![declares("src/a.rs"), declares("lib/b.rs")], None);
    let few = within(vec![row("src/main.rs", 9, Some("main"))], json!(["src"]));
    // A declaration search of a name declared twice: the declarations in its places.
    let here = within(vec![declares("src/a.rs")], json!(["src"]));
    let answer = usages_within("walk", true, &few, Some(&two), Some(&here)).unwrap();
    assert_eq!(answer["question"], "declaration walk");
    assert_eq!(answer["scopes"], json!(["src"]));
    assert_eq!(answer["rows"].as_array().unwrap().len(), 1);
    // None there: withheld. A search for the name, not its declaration: still ambiguous.
    let none = within(Vec::new(), json!(["src"]));
    assert_eq!(
        usages_within("walk", true, &few, Some(&two), Some(&none)),
        Err("no-rows")
    );
    assert_eq!(
        usages_within("walk", false, &few, Some(&two), Some(&here)),
        Err("ambiguous-declaration")
    );
    // A name nothing calls in the places searched: its one declaration only when it lies there,
    // and the answer names those places.
    let nobody = within(Vec::new(), json!(["src/a.rs"]));
    let one = result(vec![declares("src/a.rs")], None);
    let answer = usages_within("walk", false, &nobody, Some(&one), None).unwrap();
    assert_eq!(answer["scopes"], json!(["src/a.rs"]));
    assert_eq!(answer["uses"], UNCALLED);
    let elsewhere = within(Vec::new(), json!(["lib"]));
    assert_eq!(
        usages_within("walk", false, &elsewhere, Some(&one), None),
        Err("no-rows")
    );
    assert!(declared_once(&one));
    assert!(!declared_once(&two));
}
