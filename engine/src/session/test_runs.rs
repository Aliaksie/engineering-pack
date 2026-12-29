//! Test runs: whether a shell command runs a test suite, and what its output says happened.
//!
//! The result is read from the runner's own summary line, never guessed from other output.
//! A run whose exit code says it failed is failed; a summary Craft does not recognise is
//! `unknown`, never `passed`; a run in which no test executed is `failed`, because a filter
//! that matches nothing exits 0 on most runners. Output a pipe cut short (`| tail -5`) may show
//! only the last of several summaries, so from it only a failure it shows is decisive.

use serde_json::{Value, json};

/// Counts read from a runner summary.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Counts {
    executed: u64,
    failed: u64,
    skipped: u64,
}

impl Counts {
    fn add(&mut self, other: Counts) {
        self.executed += other.executed;
        self.failed += other.failed;
        self.skipped += other.skipped;
    }
}

/// What a runner's summary states: counts, or that the runner itself reported no tests.
enum Summary {
    Counts(Counts),
    NoTests,
}

/// Whether one command in a shell line runs tests. The command line may chain several
/// commands; each is looked at after environment assignments and runner wrappers.
pub fn is_test_command(command: &str) -> bool {
    command
        .split(['|', ';', '&', '\n', '(', ')'])
        .any(|segment| runs_tests(segment.split_whitespace().collect()))
}

fn runs_tests(words: Vec<&str>) -> bool {
    let mut words: Vec<&str> = words
        .into_iter()
        .skip_while(|w| w.contains('=') && !w.starts_with('-'))
        .collect();
    // Wrappers that run another command: `npx jest`, `uv run pytest`, `python -m pytest`,
    // `py -3 -m pytest`.
    loop {
        let head = words.first().map_or_else(String::new, |word| program(word));
        let skip = match (head.as_str(), words.get(1).copied()) {
            ("npx" | "bunx" | "env" | "time" | "nice" | "exec", _) => 1,
            ("pnpm" | "yarn" | "uv" | "poetry" | "pdm" | "hatch", Some("exec" | "run")) => 2,
            (python, Some("-m")) if python.starts_with("python") => 2,
            ("py", _) => match words.iter().position(|w| *w == "-m") {
                Some(at) if words[1..at].iter().all(|w| w.starts_with('-')) => at + 1,
                _ => 0,
            },
            _ => 0,
        };
        if skip == 0 || words.len() <= skip {
            break;
        }
        words.drain(..skip);
        while words.first().is_some_and(|w| w.starts_with('-')) {
            words.remove(0);
        }
    }
    let Some((first, args)) = words.split_first() else {
        return false;
    };
    let program = program(first);
    let has = |arg: &str| args.contains(&arg);
    let script = |arg: &&str| *arg == "test" || arg.starts_with("test:");
    match program.as_str() {
        "cargo" => has("test") || has("nextest"),
        "go" | "dotnet" | "bun" | "deno" => args.first() == Some(&"test"),
        "node" => args
            .iter()
            .any(|a| *a == "--test" || a.starts_with("--test=")),
        "npm" | "pnpm" | "yarn" => {
            matches!(args.first(), Some(&"test" | &"t"))
                || (args.first() == Some(&"run") && args.get(1).is_some_and(script))
                || args.first().is_some_and(script)
        }
        "jest" | "vitest" | "pytest" | "py.test" | "unittest" | "mocha" | "rspec" => true,
        "mvn" | "mvnw" | "gradle" | "gradlew" => args
            .iter()
            .any(|a| matches!(*a, "test" | "verify" | "check" | "build" | "install")),
        "make" | "just" => args.iter().any(|a| *a == "test" || *a == "check"),
        _ => false,
    }
}

/// A command word as the program it names: its file name without a Windows executable
/// extension, so `./gradlew`, `.\gradlew.bat` and `C:\bin\cargo.exe` name `gradlew` and `cargo`.
fn program(word: &str) -> String {
    let base = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let lower = base.to_ascii_lowercase();
    [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|ext| lower.strip_suffix(ext))
        .map_or_else(|| base.to_string(), str::to_string)
}

/// The runner's verdict on a test command's output: `{result, runner, executed, failed,
/// skipped, reason, exitCode}`. `exit` is the shell exit code when the host reports one.
pub fn classify(exit: Option<i64>, output: &str) -> Value {
    let found = summary(output);
    let runner = found.as_ref().map(|(runner, _)| *runner);
    let counts = match &found {
        Some((_, Summary::Counts(counts))) => Some(*counts),
        Some((_, Summary::NoTests)) => Some(Counts::default()),
        None => None,
    };
    // A summary of no executed and no failed test: the runner checked nothing, whether it
    // then exited 0 or, as some do for an empty selection, non-zero.
    let empty = counts
        .filter(|counts| counts.executed == 0 && counts.failed == 0)
        .map(|counts| {
            if counts.skipped > 0 {
                "all-skipped"
            } else {
                "zero-tests"
            }
        });
    let (result, reason) = match (exit, counts, empty) {
        (_, _, Some(empty)) => ("failed", empty),
        (Some(code), _, _) if code != 0 => ("failed", "exit-code"),
        (_, None, _) => ("unknown", "unrecognized-output"),
        (_, Some(counts), _) if counts.failed > 0 => ("failed", "failures"),
        (_, Some(_), _) => ("passed", "summary"),
    };
    let mut verdict =
        json!({"result": result, "reason": reason, "runner": runner, "exitCode": exit});
    if let Some(counts) = counts {
        verdict["executed"] = json!(counts.executed);
        verdict["failed"] = json!(counts.failed);
        verdict["skipped"] = json!(counts.skipped);
    }
    verdict
}

/// The verdict on a shell command's run of tests, as [`classify`], for output the command
/// may have cut: after a filter such as `tail` or `grep` the summary seen can be the last of
/// several (one per test binary or module), so an empty or passing one is `unknown` with the
/// reason `cut-output`. A failure the cut output shows still fails the run.
pub fn classify_command(exit: Option<i64>, output: &str, command: &str) -> Value {
    let mut verdict = classify(exit, output);
    let decisive = verdict["result"] == "failed"
        && matches!(verdict["reason"].as_str(), Some("failures" | "exit-code"));
    if !decisive && cut_output(command) {
        verdict["result"] = json!("unknown");
        verdict["reason"] = json!("cut-output");
    }
    verdict
}

/// Whether a test command's output passes through a later stage of its pipeline that can
/// drop lines: any program but `tee` and `cat`.
fn cut_output(command: &str) -> bool {
    command
        .split(['\n', ';'])
        .flat_map(|line| line.split("&&"))
        .flat_map(|list| list.split("||"))
        .any(|pipeline| {
            let stages: Vec<&str> = pipeline
                .split('|')
                .map(|stage| stage.trim_start_matches('&'))
                .collect();
            stages.iter().enumerate().any(|(at, stage)| {
                runs_tests(stage.split_whitespace().collect())
                    && stages[at + 1..].iter().any(|later| {
                        let program = later
                            .split_whitespace()
                            .find(|word| !(word.contains('=') && !word.starts_with('-')))
                            .map(program)
                            .unwrap_or_default();
                        !program.is_empty() && program != "tee" && program != "cat"
                    })
            })
        })
}

type Parser = fn(&[&str]) -> Option<Summary>;

/// The first runner whose summary the output carries.
fn summary(output: &str) -> Option<(&'static str, Summary)> {
    let lines: Vec<&str> = output.lines().map(str::trim_end).collect();
    const RUNNERS: [(&str, Parser); 7] = [
        ("cargo", cargo),
        ("maven", maven),
        ("jest", jest),
        ("vitest", vitest),
        ("pytest", pytest),
        ("unittest", unittest),
        ("node", node),
    ];
    RUNNERS
        .iter()
        .find_map(|(runner, parse)| parse(&lines).map(|summary| (*runner, summary)))
}

/// `N word` pairs in a comma- or pipe-separated summary: `1 failed, 2 passed`.
fn tokens(text: &str) -> Vec<(u64, &str)> {
    text.split([',', '|'])
        .filter_map(|part| {
            let mut words = part.split_whitespace();
            let count = words.next()?.parse().ok()?;
            Some((count, words.next()?))
        })
        .collect()
}

fn sum(tokens: &[(u64, &str)], names: &[&str]) -> u64 {
    tokens
        .iter()
        .filter(|(_, name)| names.contains(name))
        .map(|(count, _)| count)
        .sum()
}

/// The number after `label` up to the next non-digit.
fn number_after(text: &str, label: &str) -> Option<u64> {
    let rest = &text[text.find(label)? + label.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `test result: ok. 3 passed; 0 failed; 1 ignored; …`, summed over every test binary.
fn cargo(lines: &[&str]) -> Option<Summary> {
    let mut total: Option<Counts> = None;
    for line in lines {
        let Some(rest) = line.trim_start().strip_prefix("test result: ") else {
            continue;
        };
        let parts: Vec<(u64, &str)> = rest
            .split(['.', ';'])
            .filter_map(|part| {
                let mut words = part.split_whitespace();
                Some((words.next()?.parse().ok()?, words.next()?))
            })
            .collect();
        let passed = sum(&parts, &["passed"]);
        let failed = sum(&parts, &["failed"]);
        total.get_or_insert_default().add(Counts {
            executed: passed + failed,
            failed,
            skipped: sum(&parts, &["ignored"]),
        });
    }
    total.map(Summary::Counts)
}

/// Surefire's per-module aggregate `Tests run: 3, Failures: 0, Errors: 0, Skipped: 0` (the
/// per-class lines end with `-- in <class>`), or `Tests are skipped.`
fn maven(lines: &[&str]) -> Option<Summary> {
    let mut total: Option<Counts> = None;
    for line in lines {
        let Some(at) = line.find("Tests run: ") else {
            continue;
        };
        if !line.starts_with('[') || line.contains("Time elapsed") || line.contains(" -- in ") {
            continue;
        }
        let text = &line[at..];
        let (Some(run), Some(failures), Some(errors), Some(skipped)) = (
            number_after(text, "Tests run: "),
            number_after(text, "Failures: "),
            number_after(text, "Errors: "),
            number_after(text, "Skipped: "),
        ) else {
            continue;
        };
        total.get_or_insert_default().add(Counts {
            executed: run.saturating_sub(skipped),
            failed: failures + errors,
            skipped,
        });
    }
    if let Some(total) = total {
        return Some(Summary::Counts(total));
    }
    lines
        .iter()
        .any(|line| line.ends_with("Tests are skipped.") || line.contains("were executed!"))
        .then_some(Summary::NoTests)
}

/// `Tests:       1 failed, 2 passed, 3 total`, or `No tests found`.
fn jest(lines: &[&str]) -> Option<Summary> {
    if let Some(line) = lines.iter().rev().find_map(|l| l.strip_prefix("Tests:")) {
        let found = tokens(line);
        let failed = sum(&found, &["failed"]);
        return Some(Summary::Counts(Counts {
            executed: sum(&found, &["passed"]) + failed,
            failed,
            skipped: sum(&found, &["skipped", "todo", "pending"]),
        }));
    }
    lines
        .iter()
        .any(|line| line.starts_with("No tests found"))
        .then_some(Summary::NoTests)
}

/// `      Tests  1 failed | 2 passed (3)` or `Tests  no tests`, or `No test files found`.
fn vitest(lines: &[&str]) -> Option<Summary> {
    let summary = lines.iter().rev().find_map(|line| {
        let rest = line.trim_start().strip_prefix("Tests  ")?;
        (rest.ends_with(')') || rest.trim() == "no tests").then_some(rest)
    });
    if let Some(rest) = summary {
        let rest = rest.rsplit_once('(').map_or(rest, |(counts, _)| counts);
        let found = tokens(rest);
        let failed = sum(&found, &["failed"]);
        return Some(Summary::Counts(Counts {
            executed: sum(&found, &["passed"]) + failed,
            failed,
            skipped: sum(&found, &["skipped", "todo"]),
        }));
    }
    lines
        .iter()
        .any(|line| line.starts_with("No test files found"))
        .then_some(Summary::NoTests)
}

/// `===== 1 failed, 2 passed in 0.03s =====`, its `-q` form without the rule, or `no tests ran`.
fn pytest(lines: &[&str]) -> Option<Summary> {
    let line = lines.iter().rev().find_map(|line| {
        let text = line.trim_matches('=').trim();
        let (counts, time) = text.rsplit_once(" in ")?;
        let time = time.split_whitespace().next()?;
        let seconds = time.strip_suffix('s')?;
        seconds.parse::<f64>().ok()?;
        (counts == "no tests ran" || !tokens(counts).is_empty()).then_some(counts)
    })?;
    if line == "no tests ran" {
        return Some(Summary::NoTests);
    }
    let found = tokens(line);
    const KNOWN: [&str; 10] = [
        "passed",
        "failed",
        "error",
        "errors",
        "skipped",
        "deselected",
        "xfailed",
        "xpassed",
        "warning",
        "warnings",
    ];
    if found.iter().any(|(_, name)| !KNOWN.contains(name)) {
        return None;
    }
    let failed = sum(&found, &["failed", "error", "errors"]);
    Some(Summary::Counts(Counts {
        executed: sum(&found, &["passed", "xfailed", "xpassed"]) + failed,
        failed,
        skipped: sum(&found, &["skipped", "deselected"]),
    }))
}

/// `Ran 3 tests in 0.001s` then `OK (skipped=1)` / `FAILED (failures=1, errors=1)`.
fn unittest(lines: &[&str]) -> Option<Summary> {
    let at = lines
        .iter()
        .rposition(|line| line.starts_with("Ran ") && line.contains(" in "))?;
    let ran = number_after(lines[at], "Ran ")?;
    let verdict = lines[at + 1..]
        .iter()
        .find(|line| !line.trim().is_empty())
        .copied()
        .unwrap_or("");
    let skipped = number_after(verdict, "skipped=").unwrap_or(0);
    let failed = number_after(verdict, "failures=").unwrap_or(0)
        + number_after(verdict, "errors=").unwrap_or(0)
        + number_after(verdict, "unexpected successes=").unwrap_or(0);
    Some(Summary::Counts(Counts {
        executed: ran.saturating_sub(skipped),
        failed,
        skipped,
    }))
}

/// `ℹ tests 3` (spec), `# tests 3` (TAP) or `<!-- tests 3 -->` (JUnit). With process
/// isolation a test file in which no test ran is itself reported as one passing test, so
/// passing top-level entries that name a test file are not counted as tests.
fn node(lines: &[&str]) -> Option<Summary> {
    let value = |name: &str| {
        lines.iter().rev().find_map(|line| {
            let line = line.trim();
            let rest = line
                .strip_prefix("ℹ ")
                .or_else(|| line.strip_prefix("# "))
                .or_else(|| {
                    line.strip_prefix("<!-- ")
                        .and_then(|l| l.strip_suffix(" -->"))
                })?;
            rest.strip_prefix(name)?
                .strip_prefix(' ')?
                .trim()
                .parse::<u64>()
                .ok()
        })
    };
    value("tests")?;
    let pass = value("pass")?;
    let failed = value("fail").unwrap_or(0) + value("cancelled").unwrap_or(0);
    let files = lines.iter().filter(|line| file_entry(line)).count() as u64;
    Some(Summary::Counts(Counts {
        executed: pass.saturating_sub(files) + failed,
        failed,
        skipped: value("skipped").unwrap_or(0) + value("todo").unwrap_or(0),
    }))
}

/// A top-level passing node test result whose name is a test file path.
fn file_entry(line: &str) -> bool {
    let name = if let Some(rest) = line.strip_prefix("✔ ") {
        rest.rsplit_once(" (").map_or(rest, |(name, _)| name)
    } else if let Some(rest) = line.strip_prefix("ok ") {
        rest.split_once(" - ").map_or("", |(_, name)| name)
    } else if let Some(rest) = line.trim_start().strip_prefix("<testcase name=\"") {
        if line.contains("<failure") {
            return false;
        }
        rest.split_once('"').map_or("", |(name, _)| name)
    } else {
        return false;
    };
    let name = name.trim();
    !name.contains(' ')
        && [".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".jsx", ".tsx"]
            .iter()
            .any(|ext| name.ends_with(ext))
}

/// How many observed runs a session keeps, newest last.
pub const KEPT_RUNS: usize = 20;
/// How much of a command an observation keeps.
const COMMAND_CHARS: usize = 256;

/// One observed run: the verdict, the command (cut to its first characters), when, on which
/// host, and the source digest the run saw (`null` when the tree could not be fingerprinted).
pub fn observation(verdict: &Value, command: &str, host: &str, at: &str, source: &Value) -> Value {
    let mut run = verdict.clone();
    run["command"] = json!(command.chars().take(COMMAND_CHARS).collect::<String>());
    run["host"] = json!(host);
    run["at"] = json!(at);
    run["source"] = source.clone();
    run
}

/// Whether `history` holds the tool call `run` came from: the same event delivered again.
pub fn known(history: &Value, run: &Value) -> bool {
    run["call"].is_string()
        && history["runs"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|kept| kept["call"] == run["call"]))
}

/// The session's run history with `run` added, oldest runs dropped beyond [`KEPT_RUNS`]. A run
/// whose tool call (`call`) is already recorded is the same event delivered again and adds
/// nothing.
pub fn observed(history: &Value, run: Value) -> Value {
    let mut runs: Vec<Value> = history["runs"].as_array().cloned().unwrap_or_default();
    let repeated = !run["call"].is_null() && runs.iter().any(|kept| kept["call"] == run["call"]);
    if !repeated {
        runs.push(run);
    }
    let excess = runs.len().saturating_sub(KEPT_RUNS);
    runs.drain(..excess);
    let mut next = json!({"formatVersion": 1, "runs": runs});
    if let Some(pending) = history.get("pending") {
        next["pending"] = pending.clone();
    }
    next
}

/// `own` with the runs of the `earlier` history before its own, the oldest beyond [`KEPT_RUNS`]
/// dropped; a run both hold is kept once.
pub fn merged(earlier: &Value, own: &Value) -> Value {
    let of = |history: &Value| history["runs"].as_array().cloned().unwrap_or_default();
    let own_runs = of(own);
    let mut runs = of(earlier);
    runs.retain(|run| !own_runs.contains(run));
    runs.extend(own_runs);
    let excess = runs.len().saturating_sub(KEPT_RUNS);
    runs.drain(..excess);
    let mut next = own.as_object().cloned().unwrap_or_default();
    next.insert("formatVersion".into(), json!(1));
    next.insert("runs".into(), json!(runs));
    Value::Object(next)
}

/// Background test commands a session keeps while their results are awaited, newest last.
const KEPT_PENDING: usize = 8;

/// The history with a test command the host moved to the background: `{task, call, command,
/// output, source}`, `source` being the tree it started on. It is no run until its result
/// arrives. The same background task started twice is kept once.
pub fn awaited(history: &Value, started: Value) -> Value {
    let mut pending: Vec<Value> = history["pending"].as_array().cloned().unwrap_or_default();
    if !pending.iter().any(|kept| kept["task"] == started["task"]) {
        pending.push(started);
    }
    let excess = pending.len().saturating_sub(KEPT_PENDING);
    pending.drain(..excess);
    json!({"formatVersion": 1, "runs": history["runs"].as_array().cloned().unwrap_or_default(),
        "pending": pending})
}

/// The awaited background command `task`, and the history without it.
pub fn arrived(history: &Value, task: &str) -> Option<(Value, Value)> {
    let pending = history["pending"].as_array()?;
    let found = pending.iter().find(|kept| kept["task"] == task)?.clone();
    let mut next = history.clone();
    next["pending"] = pending
        .iter()
        .filter(|kept| kept["task"] != task)
        .cloned()
        .collect();
    Some((found, next))
}

/// The background tasks a host's prompt says have ended: `{task, exit, output}` from each
/// `<task-notification>` block with a finished status, `exit` null when it states no exit code
/// and `output` the file it names for the command's output.
/// A stopped task has no result of its own.
pub fn notified(prompt: &str) -> Vec<Value> {
    let field = |block: &str, name: &str| -> Option<String> {
        let (_, rest) = block.split_once(&format!("<{name}>"))?;
        let (text, _) = rest.split_once(&format!("</{name}>"))?;
        Some(text.trim().to_owned())
    };
    prompt
        .split("<task-notification>")
        .skip(1)
        .filter_map(|rest| {
            rest.split_once("</task-notification>")
                .map(|(block, _)| block)
        })
        .filter_map(|block| {
            let status = field(block, "status")?;
            if !matches!(status.as_str(), "completed" | "failed") {
                return None;
            }
            // The command's own description comes before the host's words, so the last one counts.
            let exit = field(block, "summary").and_then(|summary| {
                let (_, code) = summary.rsplit_once("exit code ")?;
                code.trim_end_matches(')').trim().parse::<i64>().ok()
            });
            Some(json!({"task": field(block, "task-id")?, "exit": exit,
                "output": field(block, "output-file")}))
        })
        .collect()
}

/// Whether a run decides anything about the code: it passed, or tests failed or the runner
/// exited with a failure. A run that executed no test, or whose output Craft could not read,
/// checked nothing that could confirm or contradict an earlier run.
fn decisive(run: &Value) -> bool {
    match run["result"].as_str() {
        Some("passed") => true,
        Some("failed") => !matches!(run["reason"].as_str(), Some("zero-tests" | "all-skipped")),
        _ => false,
    }
}

/// The words of a command that say which tests it runs: its `cd` commands and its test
/// commands, without output filters and redirections. `None` for a command cut when it was kept.
fn selection(run: &Value) -> Option<Vec<Vec<&str>>> {
    let command = run["command"].as_str()?;
    if command.chars().count() >= COMMAND_CHARS {
        return None;
    }
    Some(
        command
            .split(['|', ';', '&', '\n', '(', ')'])
            .map(|part| {
                part.split_whitespace()
                    .take_while(|word| !word.contains(['>', '<']))
                    .collect::<Vec<_>>()
            })
            .filter(|words| words.first() == Some(&"cd") || runs_tests(words.clone()))
            .collect(),
    )
}

/// Whether `pass` ran what `failure` ran: the same command, or the same one with fewer
/// words, which selects at least as much. Where tests failed, only filters may be left out: an
/// option may be what selected them. A run that failed without counting a failed test may have
/// failed for its options, so any word may be.
fn covers(pass: &Value, failure: &Value) -> bool {
    if pass["command"] == failure["command"] {
        return true;
    }
    let (Some(pass), Some(failed)) = (selection(pass), selection(failure)) else {
        return false;
    };
    let counted = failure["failed"].as_u64().is_some_and(|n| n > 0);
    pass.len() == failed.len()
        && pass.iter().zip(&failed).all(|(pass, failed)| {
            let mut kept = pass.iter().peekable();
            let mut after_option = false;
            let left_out_filters = failed.iter().all(|word| {
                let same = kept.next_if(|kept| *kept == word).is_some();
                let option = word.starts_with('-') || word.contains('=');
                let filter = !option && !after_option;
                after_option = option;
                same || !counted || filter
            });
            kept.next().is_none() && left_out_filters
        })
}

/// What the tests say about `source`, the current tree: the latest failed run observed on it
/// that no later passing run [`covers`], else the latest decisive run, or when none was
/// decisive the latest run at all. A pass of other tests does not hide a failure. A run on an
/// earlier tree, or on a tree that could not be fingerprinted, says nothing about it.
pub fn current<'a>(history: &'a Value, source: &Value) -> Option<&'a Value> {
    if source.is_null() {
        return None;
    }
    let on_tree: Vec<&Value> = history["runs"]
        .as_array()?
        .iter()
        .rev()
        .filter(|run| &run["source"] == source)
        .collect();
    let latest = on_tree.first()?;
    let decided: Vec<&&Value> = on_tree.iter().filter(|run| decisive(run)).collect();
    let open = decided.iter().enumerate().find(|(at, run)| {
        run["result"] == "failed"
            && !decided[..*at]
                .iter()
                .any(|later| later["result"] == "passed" && covers(later, run))
    });
    Some(
        open.map(|(_, run)| *run)
            .or(decided.first().copied())
            .unwrap_or(latest),
    )
}

/// Whether an observed `status` shows the tests succeeding: they passed, or the command ended
/// with exit code 0 and output of a runner Craft does not read.
pub fn succeeded(status: &Value) -> bool {
    status["status"] == "passed"
        || (status["status"] == "unknown"
            && status["reason"] == "unrecognized-output"
            && status["exitCode"] == 0)
}

/// A ledger record that asks for the observed run (`"tests": "observed"`), completed from
/// `run`, the run [`current`] picks on the current tree: its counts, verdict, tree and
/// time replace whatever the record declared about them.
pub fn evidence(record: &Value, run: &Value) -> Result<Value, String> {
    let execution = match run["result"].as_str() {
        Some("passed") => "passed",
        Some("failed") => "failed",
        _ => {
            return Err("the latest test run observed on the current tree has no summary Craft recognizes; run it as a declared project check with craft check and name that check: \"tests\": \"observed:<check id>\"".into());
        }
    };
    let mut record = record.clone();
    record["tests"] = observed_tests(run);
    record["execution"] = json!(execution);
    record["support"] = json!("verified");
    record["binding"] = json!({"kind": "repository", "identity": run["source"]});
    record["observedAt"] = run["at"].clone();
    for (field, value) in [("artifact", &run["command"]), ("basis", &run["command"])] {
        if record.get(field).is_none() {
            record[field] = value.clone();
        }
    }
    if record.get("reporter").is_none() {
        record["reporter"] = json!(format!(
            "craft observed on {}",
            run["host"].as_str().unwrap_or("host")
        ));
    }
    Ok(record)
}

/// The `tests` an observed run gives a ledger record. Counts the runner's summary did not
/// report (a failure exit with no recognized summary) stay out: unknown, not zero.
fn observed_tests(run: &Value) -> Value {
    let mut tests = json!({"runner": run["runner"], "source": "observed"});
    for count in ["executed", "failed", "skipped"] {
        if let Some(n) = run[count].as_u64() {
            tests[count] = json!(n);
        }
    }
    tests
}

/// A ledger record completed from the newest `craft check` run of check `id` on the current
/// tree: `history` is the session's check history and `sources` and `contents` the digests
/// that stand for the tree now, the current one first.
pub fn check_evidence(
    record: &Value,
    id: &str,
    history: &Value,
    sources: &[Value],
    contents: &[Value],
) -> Result<Value, String> {
    let missing = || {
        format!(
            "no craft check run of {id} on all its changed files of the current tree in this session; run craft check with --session first"
        )
    };
    let on_tree = |run: &&Value| {
        sources.contains(&run["source"])
            || (!run["content"].is_null() && contents.contains(&run["content"]))
    };
    let current = sources.first().ok_or_else(missing)?;
    let (run, result) = history["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(on_tree)
        .find_map(|run| {
            let result = run["checks"].as_array()?.iter().find(|c| c["id"] == id)?;
            // A pass that left out changed files, or does not say, is no evidence for the tree.
            if result["result"] == "passed" && !crate::checks::covers_all(result) {
                return None;
            }
            Some((run, result))
        })
        .ok_or_else(missing)?;
    let execution = match result["result"].as_str() {
        Some("passed") => "passed",
        Some("failed" | "timed-out") => "failed",
        _ => "not-available",
    };
    let mut record = record.clone();
    let mut tests = observed_tests(&result["tests"]);
    tests["runner"] = json!(format!("craft check {id}"));
    record["tests"] = tests;
    record["execution"] = json!(execution);
    record["support"] = json!("verified");
    record["binding"] = json!({"kind": "repository", "identity": current});
    record["observedAt"] = run["at"].clone();
    for (field, value) in [
        ("artifact", format!("craft check {id}")),
        ("basis", format!("craft check {id}")),
        ("reporter", "craft check".to_owned()),
    ] {
        if record.get(field).is_none() {
            record[field] = json!(value);
        }
    }
    Ok(record)
}

/// Whether a submitted record's `tests` may say `source: observed`: Craft gave it, either now
/// from a run in `history` (same tree, time, counts and result) or in the ledger already `saved`.
/// A record that declares its own counts says `declared`.
pub fn vouched(record: &Value, history: &Value, saved: &Value) -> bool {
    if record["tests"]["source"] != "observed" {
        return true;
    }
    let kept = saved["records"]
        .as_array()
        .is_some_and(|records| records.contains(record));
    kept || history["runs"].as_array().is_some_and(|runs| {
        runs.iter().any(|run| {
            !run["source"].is_null()
                && record["binding"]["identity"] == run["source"]
                && record["observedAt"] == run["at"]
                && record["tests"] == observed_tests(run)
                && record["execution"] == run["result"]
        })
    })
}

/// Why a declared passing verification is refused: the run [`current`] picks on the current
/// tree failed. A tree with no observed run leaves the declaration as it was.
pub fn refutes_pass(status: &Value) -> Option<String> {
    (status["status"] == "failed").then(|| {
        format!(
            "verification passed contradicts the test run that decides the current tree ({} {}, `{}`); rerun that command or record a quality-failure",
            status["runner"].as_str().unwrap_or("unknown runner"),
            status["reason"].as_str().unwrap_or("failed"),
            status["command"].as_str().unwrap_or_default(),
        )
    })
}

/// The test status of the current tree: `passed`, `failed` or `unknown` by the run
/// [`current`] picks on it; `not-run` when none was observed.
pub fn status(history: &Value, source: &Value) -> Value {
    match current(history, source) {
        Some(run) => json!({
            "status": run["result"], "reason": run["reason"], "runner": run["runner"],
            "executed": run["executed"], "at": run["at"], "command": run["command"],
            "exitCode": run["exitCode"],
        }),
        None => json!({"status": "not-run"}),
    }
}

#[cfg(test)]
mod tests;
