//! Rules a project declares in `standards[].match` are checked by `craft check` on the
//! changed files: a forbidden pattern on the lines the change adds, a required one in the
//! whole file, and any change to a protected path. An `error` finding fails the run, as it
//! fails a Git hook or CI that runs the same command.
mod support;
use serde_json::{Value, json};
use support::Repo;

const PROJECT: &str = r#"{"formatVersion":1,
  "standards":[
    {"id":"no-axios","severity":"error","message":"Use web/net instead of axios",
     "match":{"files":["web/**/*.ts"],"forbid":"from ['\"]axios['\"]"}},
    {"id":"spdx","severity":"warn","message":"Add the SPDX header",
     "match":{"files":["*.ts"],"require":"^// SPDX-License-Identifier:"}},
    {"id":"migrations","severity":"error","message":"Add a new migration instead",
     "match":{"files":["db/migrations/**"]}}]}"#;

fn repo() -> Repo {
    Repo::new(
        "rules",
        &[
            (".craft/project.json", PROJECT),
            (
                "web/src/old.ts",
                "// SPDX-License-Identifier: MIT\nimport a from 'axios'\n",
            ),
            ("db/migrations/001.sql", "create table a;\n"),
            ("docs/a.md", "a\n"),
        ],
    )
}

fn check(repo: &Repo, args: &[&str]) -> (i32, Value) {
    let mut argv: Vec<String> = ["check", "--root", repo.path(), "--json"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    argv.extend(args.iter().map(|arg| arg.to_string()));
    let outcome = craft_application::cli::run_structured(&argv);
    let value = serde_json::from_str(&outcome.stdout)
        .unwrap_or_else(|_| panic!("exit {}: {}", outcome.exit_code, outcome.stderr));
    (outcome.exit_code, value)
}

fn entry<'a>(report: &'a Value, id: &str) -> &'a Value {
    ["checks", "skipped"]
        .iter()
        .flat_map(|field| report[*field].as_array().into_iter().flatten())
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("no {id} in {report}"))
}

fn lines(verdict: &Value) -> Vec<Value> {
    verdict["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|file| file["findings"].as_array().cloned().unwrap_or_default())
        .map(|finding| finding["line"].clone())
        .collect()
}

#[test]
fn a_forbidden_pattern_fails_on_added_lines_only() {
    let repo = repo();
    repo.write(
        "web/src/old.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\nimport b from \"axios\"\n",
    );
    let (exit, report) = check(&repo, &[]);
    assert_eq!(exit, 1, "{report}");
    assert_eq!(report["result"], "failed");
    let axios = entry(&report, "no-axios");
    assert_eq!(axios["kind"], "rule");
    assert_eq!(axios["result"], "failed");
    assert_eq!(axios["reason"], "error-finding");
    assert_eq!(
        lines(axios),
        [json!(3)],
        "the line already committed is not this change's: {axios}"
    );
    assert_eq!(axios["findings"][0]["file"], "web/src/old.ts");
    assert_eq!(axios["findings"][0]["findings"][0]["rule"], "no-axios");
    assert_eq!(entry(&report, "spdx")["result"], "passed");
    assert!(
        !report.to_string().contains("\"migrations\""),
        "a rule whose files did not change is not planned: {report}"
    );

    let all = check(&repo, &["--all"]).1;
    assert_eq!(
        lines(entry(&all, "no-axios")),
        [json!(2), json!(3)],
        "a run over all files reads them whole"
    );
}

#[test]
fn a_warning_reports_without_failing_and_a_new_file_counts_every_line() {
    let repo = repo();
    repo.write("web/src/new.ts", "export const x = 1\n");
    let (exit, report) = check(&repo, &[]);
    assert_eq!(exit, 0, "{report}");
    assert_eq!(report["result"], "passed");
    let spdx = entry(&report, "spdx");
    assert_eq!(spdx["result"], "passed");
    assert_eq!(spdx["findings"][0]["severity"], "warn");
    assert_eq!(spdx["findings"][0]["file"], "web/src/new.ts");

    repo.write("web/src/new.ts", "import c from 'axios'\n");
    let report = check(&repo, &[]).1;
    assert_eq!(lines(entry(&report, "no-axios")), [json!(1)]);
}

#[test]
fn a_change_to_a_protected_path_fails() {
    let repo = repo();
    repo.write("db/migrations/001.sql", "create table a;\nalter table a;\n");
    let (exit, report) = check(&repo, &[]);
    assert_eq!(exit, 1, "{report}");
    assert_eq!(entry(&report, "migrations")["result"], "failed");
}

#[test]
fn a_base_reads_the_lines_added_since_it_and_rules_can_be_switched_off() {
    let repo = repo();
    repo.git(&["branch", "start"]);
    repo.write(
        "web/src/old.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\nimport b from 'axios'\n",
    );
    repo.git(&["commit", "-qam", "axios"]);
    assert_eq!(
        check(&repo, &[]).1["result"],
        "nothing-run",
        "a clean tree alone"
    );
    let (exit, report) = check(&repo, &["--stage", "ci", "--base", "start"]);
    assert_eq!(exit, 1, "{report}");
    assert_eq!(lines(entry(&report, "no-axios")), [json!(3)]);

    repo.write(
        ".craft/project.json",
        &PROJECT.replacen(
            "{\"formatVersion\":1,",
            "{\"formatVersion\":1,\"routing\":{\"standardChecks\":false},",
            1,
        ),
    );
    let (exit, off) = check(&repo, &["--stage", "ci", "--base", "start"]);
    assert_eq!(exit, 0, "{off}");
    assert!(
        off["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|entry| entry["kind"] != "rule"),
        "{off}"
    );
}

#[test]
fn an_invalid_rule_is_refused_with_its_id() {
    let repo = repo();
    repo.write(
        ".craft/project.json",
        r#"{"formatVersion":1,"standards":[{"id":"bad","severity":"error","message":"m","match":{"forbid":"(open"}}]}"#,
    );
    let error = repo.cli(&["check"]).unwrap_err();
    assert!(
        error.contains("standard bad match.forbid is not a valid pattern"),
        "{error}"
    );
}

fn check_at(root: &str, args: &[&str]) -> (i32, Value) {
    let mut argv: Vec<String> = ["check", "--root", root, "--json"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    argv.extend(args.iter().map(|arg| arg.to_string()));
    let outcome = craft_application::cli::run_structured(&argv);
    let value = serde_json::from_str(&outcome.stdout)
        .unwrap_or_else(|_| panic!("exit {}: {}", outcome.exit_code, outcome.stderr));
    (outcome.exit_code, value)
}

#[test]
fn an_error_rule_fails_on_a_file_it_cannot_read_and_a_protected_path_reads_none() {
    let repo = repo();
    let large = format!("// SPDX-License-Identifier: MIT\n{}", "x\n".repeat(300_000));
    repo.write("web/src/big.ts", &large);
    repo.write("db/migrations/blob.sql", &"y".repeat(600_000));
    let (exit, report) = check(&repo, &[]);
    assert_eq!(exit, 1, "{report}");
    let axios = entry(&report, "no-axios");
    assert_eq!(axios["result"], "failed");
    assert_eq!(axios["reason"], "file-not-read");
    assert_eq!(axios["unread"][0]["file"], "web/src/big.ts");
    let migrations = entry(&report, "migrations");
    assert_eq!(migrations["reason"], "error-finding", "{migrations}");
    assert!(migrations.get("unread").is_none(), "{migrations}");
    assert_eq!(
        entry(&report, "spdx")["reason"],
        "no-error-finding",
        "an unread file fails only an error rule"
    );
}

#[test]
fn a_run_over_all_files_finds_no_change_to_a_protected_path() {
    let repo = repo();
    let (exit, report) = check(&repo, &["--all"]);
    assert_eq!(
        entry(&report, "migrations")["result"],
        "skipped",
        "{report}"
    );
    assert_eq!(
        exit, 1,
        "the committed axios import is found whole: {report}"
    );
}

#[test]
fn a_project_below_the_top_of_its_checkout_reads_its_own_added_lines() {
    let repo = Repo::new(
        "rules-below",
        &[
            ("web/.craft/project.json", PROJECT),
            (
                "web/web/a.ts",
                "// SPDX-License-Identifier: MIT\nimport a from 'axios'\n",
            ),
            ("other.ts", "x\n"),
        ],
    );
    repo.write(
        "web/web/a.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\nimport b from 'axios'\n",
    );
    let web = repo.root.join("web");
    let (exit, report) = check_at(web.to_str().unwrap(), &[]);
    assert_eq!(exit, 1, "{report}");
    let axios = entry(&report, "no-axios");
    assert_eq!(axios["findings"][0]["file"], "web/a.ts");
    assert_eq!(lines(axios), [json!(3)]);
}

/// A hook event of session `S-R` in `repo`, as a host reports it.
fn event(repo: &Repo, lifecycle: &str, extra: Value) -> Value {
    let mut input = json!({
        "handler": "deliver", "host": "claude", "package": "craft-delivery",
        "lifecycle": lifecycle, "scope": "any", "inputStatus": "complete", "tool": "other",
        "contextSupported": true, "cwd": repo.path(), "session": "S-R",
    });
    for (key, value) in extra.as_object().unwrap() {
        input[key] = value.clone();
    }
    craft_application::hook::host::run(&input).unwrap()
}

fn edited(repo: &Repo, file: &str) -> Value {
    let path = repo.root.join(file);
    event(
        repo,
        "after-tool",
        json!({"tool": "edit", "file": path.to_string_lossy()}),
    )
}

/// The rule verdict on `file` an edit hook reported, if any.
fn reported<'a>(decision: &'a Value, rule: &str) -> Option<&'a Value> {
    decision["standards"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|verdict| verdict["standard"] == rule)
}

#[test]
fn an_edit_hears_the_same_rule_findings_craft_check_gives_once_until_fixed() {
    let repo = repo();
    repo.write(
        "web/src/old.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\nimport b from 'axios'\n",
    );
    let decision = edited(&repo, "web/src/old.ts");
    assert_eq!(
        decision["decision"], "allow",
        "an edit-time rule reports only"
    );
    let axios = reported(&decision, "no-axios").unwrap_or_else(|| panic!("{decision}"));
    assert_eq!(axios["severity"], "error");
    assert_eq!(axios["findings"][0]["line"], 3);
    assert_eq!(
        axios["findings"][0]["message"],
        "Use web/net instead of axios"
    );
    let check = check(&repo, &[]).1;
    assert_eq!(
        entry(&check, "no-axios")["findings"][0]["findings"],
        axios["findings"],
        "the session and craft check agree"
    );
    assert!(
        reported(&decision, "spdx").is_none(),
        "the header is there: {decision}"
    );

    repo.write(
        "web/src/old.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\nimport b from 'axios'\n// more\n",
    );
    assert!(
        reported(&edited(&repo, "web/src/old.ts"), "no-axios").is_none(),
        "a finding the session heard is not said again"
    );

    repo.write(
        "web/src/old.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\n",
    );
    assert!(reported(&edited(&repo, "web/src/old.ts"), "no-axios").is_none());
    repo.write(
        "web/src/old.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\nimport c from 'axios'\n",
    );
    assert!(
        reported(&edited(&repo, "web/src/old.ts"), "no-axios").is_some(),
        "fixed, then written again: said again"
    );

    repo.write("db/migrations/001.sql", "create table a;\n-- note\n");
    let migrations = edited(&repo, "db/migrations/001.sql");
    assert_eq!(
        reported(&migrations, "migrations").unwrap()["findings"][0]["rule"],
        "migrations"
    );
    repo.write("db/migrations/001.sql", "create table a;\n");
    assert!(
        reported(&edited(&repo, "db/migrations/001.sql"), "migrations").is_none(),
        "a protected file back as committed is no change"
    );
}

#[test]
fn a_turn_ends_with_the_rule_findings_no_edit_hook_reported() {
    let repo = repo();
    event(&repo, "session-start", json!({}));
    let shell = json!({"tool": "shell", "command": "sh ./write.sh"});
    event(&repo, "before-tool", shell.clone());
    repo.write(
        "web/src/old.ts",
        "// SPDX-License-Identifier: MIT\nimport a from 'axios'\nimport b from 'axios'\n",
    );
    repo.write("web/src/new.ts", "export const x = 1\n");
    event(&repo, "after-tool", shell);
    let decision = event(&repo, "turn-end", json!({}));
    let findings = decision["stop"]["findings"]
        .as_array()
        .unwrap_or_else(|| panic!("{decision}"));
    let seen: Vec<(&str, &str, Option<u64>, &str)> = findings
        .iter()
        .map(|finding| {
            (
                finding["file"].as_str().unwrap(),
                finding["rule"].as_str().unwrap(),
                finding["line"].as_u64(),
                finding["severity"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert!(
        seen.contains(&("web/src/old.ts", "no-axios", Some(3), "error")),
        "{seen:?}"
    );
    assert!(
        seen.contains(&("web/src/new.ts", "spdx", None, "warn")),
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|(_, _, line, _)| *line == Some(2)),
        "a committed line is not this turn's: {seen:?}"
    );
    assert!(
        event(&repo, "turn-end", json!({})).get("stop").is_none(),
        "said once"
    );
}
