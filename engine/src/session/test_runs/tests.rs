use super::*;

#[test]
fn test_commands_are_recognised_through_wrappers_and_chains() {
    for command in [
        "cargo test -q -p craft-engine --lib standards",
        "cd app && npm test",
        "npm run test:unit",
        "pnpm test",
        "CI=1 npx --no-install vitest run",
        "uv run pytest -k orders",
        "python3 -m pytest tests/",
        "python -m unittest discover",
        "node --test tests/*.test.mjs 2>&1 | tail -5",
        "./mvnw -B verify",
        "./gradlew test",
        "go test ./...",
        ".\\gradlew.bat test",
        "gradlew test",
        "mvnw.cmd -B verify",
        "npm.cmd test",
        "C:\\Users\\dev\\.cargo\\bin\\cargo.exe test",
        "py -m pytest",
        "py -3.12 -m pytest -q",
    ] {
        assert!(is_test_command(command), "{command}");
    }
    for command in [
        "cargo build",
        "git commit -m test",
        "grep -rn test src",
        "npm install",
        "node scripts/build.mjs",
        "ls tests",
        "py -c test",
        "cargo.exe build",
    ] {
        assert!(!is_test_command(command), "{command}");
    }
}

#[test]
fn a_success_text_from_an_unknown_runner_is_unknown_and_its_failure_failed() {
    let ok = classify(Some(0), "All good! 12 checks fine.\n");
    assert_eq!(ok["result"], "unknown");
    assert_eq!(ok["runner"], Value::Null);
    assert_eq!(classify(Some(1), "boom\n")["result"], "failed");
}

#[test]
fn a_summary_with_failures_fails_even_when_the_exit_code_was_lost_in_a_pipe() {
    let output = "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    let verdict = classify(Some(0), output);
    assert_eq!(verdict["result"], "failed");
    assert_eq!(verdict["reason"], "failures");
    // No exit code from the host: the summary alone decides.
    assert_eq!(classify(None, output)["result"], "failed");
}

#[test]
fn output_a_pipe_cut_says_nothing_about_tests_it_does_not_show() {
    // Cargo ran a library with 10 tests; `tail` kept only the last binary's summary.
    let last = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 0.00s\n";
    let cut = "cargo test -q -p craft-engine layers 2>&1 | tail -4";
    assert_eq!(classify(Some(0), last)["reason"], "zero-tests");
    let verdict = classify_command(Some(0), last, cut);
    assert_eq!(
        (verdict["result"].as_str(), verdict["reason"].as_str()),
        (Some("unknown"), Some("cut-output"))
    );
    let passed = "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    assert_eq!(classify_command(Some(0), passed, cut)["result"], "unknown");
    let failed = "test result: FAILED. 9 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    assert_eq!(classify_command(Some(0), failed, cut)["reason"], "failures");
    // Whole output: kept by `tee` and `cat`, or a pipe that comes before the runner.
    for whole in [
        "cargo test 2>&1 | tee test.log",
        "cargo test | cat",
        "printf 'y' | cargo test",
        "cargo test && git status | head -3",
        "cargo test || echo failed | tail -1",
    ] {
        assert_eq!(
            classify_command(Some(0), last, whole)["reason"],
            "zero-tests",
            "{whole}"
        );
    }
    for cut in [
        "npm test |& tail -5",
        "pytest -q | grep -v PASSED",
        "cargo test 2>&1 | LC_ALL=C sed -n '1,40p'",
    ] {
        assert_eq!(
            classify_command(Some(0), last, cut)["reason"],
            "cut-output",
            "{cut}"
        );
    }
}

#[test]
fn output_cut_before_the_summary_is_unknown() {
    let verdict = classify(Some(0), "running 3 tests\ntest a ... ok\n");
    assert_eq!(verdict["result"], "unknown");
}

#[test]
fn only_a_run_on_the_current_tree_speaks_for_it() {
    let pass = classify(
        Some(0),
        "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n",
    );
    let zero = classify(
        Some(0),
        "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 0.00s\n",
    );
    let mut history = Value::Null;
    history = observed(
        &history,
        observation(&pass, "cargo test", "claude", "t1", &json!("A")),
    );
    history = observed(
        &history,
        observation(&zero, "cargo test nomatch", "claude", "t2", &json!("B")),
    );
    assert_eq!(status(&history, &json!("A"))["status"], "passed");
    assert_eq!(status(&history, &json!("B"))["status"], "failed");
    assert_eq!(status(&history, &json!("B"))["reason"], "zero-tests");
    // An edit since the run: the tree has no run yet.
    assert_eq!(status(&history, &json!("C"))["status"], "not-run");
    // An unfingerprinted tree is never matched.
    let blind = observed(
        &Value::Null,
        observation(&pass, "cargo test", "codex", "t3", &Value::Null),
    );
    assert_eq!(status(&blind, &Value::Null)["status"], "not-run");
}

#[test]
fn a_run_that_checked_nothing_leaves_an_earlier_verdict_on_the_tree_standing() {
    let pass = classify(
        Some(0),
        "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n",
    );
    let fail = classify(
        Some(101),
        "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n",
    );
    let zero = classify(Some(0), "[INFO] Tests are skipped.\n");
    let unread = classify(Some(0), "");
    let empty_exit = classify(Some(1), "No tests found, exiting with code 1\n");
    assert_eq!(empty_exit["reason"], "zero-tests");
    let at = |history: &Value, verdict: &Value, command: &str| {
        observed(
            history,
            observation(verdict, command, "claude", "t", &json!("A")),
        )
    };
    let mut history = at(&Value::Null, &pass, "cargo test");
    for (verdict, command) in [
        (&zero, "mvn -DskipTests install"),
        (&unread, "cargo test --no-run"),
        (&empty_exit, "npx jest nomatch"),
    ] {
        history = at(&history, verdict, command);
        assert_eq!(
            status(&history, &json!("A"))["status"],
            "passed",
            "{command}"
        );
        assert_eq!(refutes_pass(&status(&history, &json!("A"))), None);
    }
    // A failure is decisive and stands over the pass before it, whatever follows it.
    history = at(&history, &fail, "cargo test");
    history = at(&history, &zero, "cargo test nomatch");
    assert_eq!(status(&history, &json!("A"))["reason"], "exit-code");
    assert!(refutes_pass(&status(&history, &json!("A"))).is_some());
    // With no decisive run, the latest run is what the tree has.
    let alone = at(&Value::Null, &zero, "cargo test nomatch");
    assert_eq!(status(&alone, &json!("A"))["reason"], "zero-tests");
}

#[test]
fn observed_counts_are_vouched_for_only_by_a_run_or_the_saved_ledger() {
    let fail = classify(Some(2), "boom\n");
    let pass = classify(Some(0), "Ran 2 tests in 0.0s\n\nOK\n");
    let mut history = Value::Null;
    for (verdict, at) in [(&fail, "t1"), (&pass, "t2")] {
        history = observed(
            &history,
            observation(verdict, "pytest", "codex", at, &json!("A")),
        );
    }
    let asked = json!({"id": "r", "tests": "observed"});
    let filled = evidence(&asked, current(&history, &json!("A")).unwrap()).unwrap();
    assert_eq!(filled["tests"]["executed"], 2);
    assert!(vouched(&filled, &history, &Value::Null));
    // A failure without a summary has no counts: unknown, not zero.
    let failed = evidence(&asked, &history["runs"][0]).unwrap();
    assert_eq!(
        failed["tests"],
        json!({"runner": null, "source": "observed"})
    );
    // Counts changed by hand, or a run Craft never saw, are not vouched for...
    let mut forged = filled.clone();
    forged["tests"]["executed"] = json!(9);
    assert!(!vouched(&forged, &history, &Value::Null));
    // ...unless the saved ledger already holds the record as it is.
    let saved = json!({"formatVersion": 2, "records": [forged.clone()]});
    assert!(vouched(&forged, &Value::Null, &saved));
    let declared = json!({"tests": {"source": "declared", "runner": "x", "executed": 1}});
    assert!(vouched(&declared, &Value::Null, &Value::Null));
}

#[test]
fn the_history_keeps_the_latest_runs_and_short_commands() {
    let pass = classify(Some(0), "Ran 1 test in 0.0s\n\nOK\n");
    let mut history = Value::Null;
    for n in 0..KEPT_RUNS + 5 {
        let run = observation(
            &pass,
            &format!("pytest {n} {}", "x".repeat(400)),
            "codex",
            "t",
            &json!(n),
        );
        history = observed(&history, run);
    }
    let runs = history["runs"].as_array().unwrap();
    assert_eq!(runs.len(), KEPT_RUNS);
    assert_eq!(runs[0]["source"], 5);
    assert_eq!(
        runs[0]["command"].as_str().unwrap().chars().count(),
        COMMAND_CHARS
    );
}

fn ran(command: &str, exit: i64, passed: u64, failed: u64) -> Value {
    let output = format!("test result: x. {passed} passed; {failed} failed; 0 ignored");
    let verdict = classify(Some(exit), if passed + failed > 0 { &output } else { "" });
    observation(
        &verdict,
        command,
        "claude",
        "2026-12-22T08:00:00.000Z",
        &json!("tree"),
    )
}

fn decided(runs: &[Value]) -> String {
    let history = json!({"runs": runs});
    status(&history, &json!("tree"))["status"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_failure_on_the_tree_stays_until_a_run_that_covers_it_passes() {
    let failed = |command: &str| ran(command, 101, 2, 1);
    let passed = |command: &str| ran(command, 0, 3, 0);
    let after = |failure: &str, pass: &str| decided(&[failed(failure), passed(pass)]);
    // The same command, however its output is shown, or one with fewer filters.
    assert_eq!(after("cargo test", "cargo test"), "passed");
    assert_eq!(after("cargo test 2>&1 | tee log", "cargo test"), "passed");
    assert_eq!(after("cargo test parses", "cargo test"), "passed");
    // Other tests, another package, another folder, an option that selected what failed.
    assert_eq!(after("cargo test", "cargo test parses"), "failed");
    assert_eq!(after("cargo test -p a", "cargo test -p b"), "failed");
    assert_eq!(after("cd a && cargo test", "cd b && cargo test"), "failed");
    assert_eq!(after("cargo test -- --ignored", "cargo test"), "failed");
    // It is the failure that is named, and a later rerun that settles it.
    let history = [failed("cargo test -p a"), passed("cargo test -p b")];
    let open = status(&json!({"runs": history}), &json!("tree"));
    assert_eq!(open["command"], "cargo test -p a");
    let [failure, other] = history;
    assert_eq!(
        decided(&[failure, other, passed("cargo test -p a")]),
        "passed"
    );
    // A command that failed for a mistyped option is settled by the one without it.
    let mistyped = ran("cargo test --no-such", 1, 0, 0);
    assert_eq!(decided(&[mistyped, passed("cargo test")]), "passed");
    // A pass before the failure settles nothing.
    assert_eq!(
        decided(&[passed("cargo test"), failed("cargo test")]),
        "failed"
    );
}

#[test]
fn a_command_cut_when_kept_is_covered_only_by_itself() {
    let long = format!("cargo test {}", "x".repeat(COMMAND_CHARS));
    let runs = |pass: &str| decided(&[ran(&long, 101, 2, 1), ran(pass, 0, 3, 0)]);
    assert_eq!(runs("cargo test"), "failed");
    assert_eq!(runs(&long), "passed");
}

#[test]
fn the_same_tool_call_is_one_run() {
    let mut run = ran("cargo test", 0, 3, 0);
    run["call"] = json!("c1");
    let once = observed(&Value::Null, run.clone());
    assert_eq!(observed(&once, run.clone()), once);
    run["call"] = json!("c2");
    assert_eq!(observed(&once, run)["runs"].as_array().unwrap().len(), 2);
    // Without an id nothing says two equal runs are one event.
    let plain = ran("cargo test", 0, 3, 0);
    let twice = observed(&observed(&Value::Null, plain.clone()), plain);
    assert_eq!(twice["runs"].as_array().unwrap().len(), 2);
}

#[test]
fn a_background_command_is_awaited_until_its_notification() {
    let started = |task: &str| json!({"task": task, "command": "cargo test", "source": "tree"});
    let waiting = awaited(&awaited(&Value::Null, started("b1")), started("b1"));
    assert_eq!(waiting["pending"].as_array().unwrap().len(), 1);
    assert_eq!(waiting["runs"], json!([]));
    // A run recorded meanwhile keeps what is awaited.
    let waiting = observed(&waiting, ran("cargo test", 0, 3, 0));
    assert!(arrived(&waiting, "b2").is_none());
    let (found, left) = arrived(&waiting, "b1").unwrap();
    assert_eq!(found["source"], "tree");
    assert_eq!(left["pending"], json!([]));
    assert_eq!(left["runs"].as_array().unwrap().len(), 1);

    let note = |id: &str, status: &str, summary: &str| {
        format!(
            "<task-notification>\n<task-id>{id}</task-id>\n<output-file>/t/{id}</output-file>\n<status>{status}</status>\n<summary>{summary}</summary>\n</task-notification>\n"
        )
    };
    let prompt = [
        note(
            "b1",
            "completed",
            "Background command \"exit code 7\" completed (exit code 0)",
        ),
        note(
            "b2",
            "failed",
            "Background command \"t\" failed with exit code 101",
        ),
        note("b3", "killed", "Background command \"t\" was stopped"),
        note("b4", "completed", "Agent finished"),
    ]
    .concat();
    assert_eq!(
        notified(&prompt),
        [
            json!({"task": "b1", "exit": 0, "output": "/t/b1"}),
            json!({"task": "b2", "exit": 101, "output": "/t/b2"}),
            json!({"task": "b4", "exit": null, "output": "/t/b4"}),
        ]
    );
    assert!(notified("cargo test completed").is_empty());
}

#[test]
fn an_observed_record_cannot_state_another_result_than_its_run() {
    let run = ran("cargo test", 101, 3, 0);
    assert_eq!(run["result"], "failed", "the exit code decides");
    let history = observed(&Value::Null, run.clone());
    let mut record = evidence(&json!({"id": "r"}), &run).unwrap();
    assert!(vouched(&record, &history, &Value::Null));
    record["execution"] = json!("passed");
    assert!(!vouched(&record, &history, &Value::Null));
}

#[test]
fn a_check_run_is_evidence_for_its_own_check_on_the_current_tree() {
    let history = json!({"runs": [
        {"at": "t1", "source": "old", "content": "c0", "checks": [{"id": "lint", "result": "passed"}]},
        {"at": "t2", "source": "tree", "content": "c1", "checks": [
            {"id": "unit", "result": "passed", "leftOut": {"count": 0, "files": []},
                "tests": {"runner": "cargo", "executed": 3, "failed": 0, "skipped": 0}},
            {"id": "part", "result": "passed", "leftOut": {"count": 1, "files": ["a"]}},
            {"id": "unsaid", "result": "passed"},
            {"id": "slow", "result": "timed-out"}, {"id": "gone", "result": "not-started"}]}]});
    let of = |id: &str| {
        check_evidence(
            &json!({"id": "r"}),
            id,
            &history,
            &[json!("tree")],
            &[json!("c1")],
        )
    };
    let unit = of("unit").unwrap();
    assert_eq!(unit["execution"], "passed");
    assert_eq!(
        unit["tests"],
        json!({"runner": "craft check unit", "source": "observed", "executed": 3, "failed": 0, "skipped": 0})
    );
    assert_eq!(unit["binding"]["identity"], "tree");
    assert_eq!(of("slow").unwrap()["execution"], "failed");
    assert_eq!(of("gone").unwrap()["execution"], "not-available");
    // A pass on some of the changed files, or one that does not say, is no evidence.
    assert!(of("part").is_err() && of("unsaid").is_err());
    assert!(
        of("lint")
            .unwrap_err()
            .contains("no craft check run of lint")
    );
}
