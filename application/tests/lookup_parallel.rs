//! Lookups that only read the index run side by side: over an unchanged tree, parallel
//! `locate --implementations` calls and parallel after-search answers all succeed. A refresh
//! that writes the store still holds it alone, and a lookup meanwhile waits for it, or says
//! the index is being refreshed once its wait is spent.
mod support;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use support::Repo;

const PARALLEL: usize = 8;
const ANSWERED: &str = "Project Intelligence for the search just run";

fn project(name: &str) -> Repo {
    let mut files = Vec::new();
    for n in 0..PARALLEL {
        files.push((
            format!("p/Store{n}.java"),
            format!("package p;\nclass Store{n} {{\n  long save{n}(long cents) {{ return cents; }}\n}}\n"),
        ));
        files.push((
            format!("p/Use{n}.java"),
            format!(
                "package p;\nclass Use{n} {{\n  long run(Store{n} s) {{\n    return s.save{n}(10);\n  }}\n}}\n"
            ),
        ));
    }
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let repo = Repo::new(name, &borrowed);
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);
    repo
}

fn locate(root: &str, value: &str) -> craft_application::Outcome {
    let argv: Vec<String> = ["locate", "--root", root, "--implementations", value]
        .into_iter()
        .map(str::to_string)
        .collect();
    craft_application::cli::run_structured(&argv)
}

/// The callers a successful lookup reports, as `path:line`.
fn callers(outcome: &craft_application::Outcome) -> Vec<String> {
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    let result: Value = serde_json::from_str(&outcome.stdout).unwrap();
    assert_eq!(result["coverage"]["complete"], true, "{result:#}");
    result["callers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "{}:{}",
                c["call"]["path"].as_str().unwrap(),
                c["call"]["line"]
            )
        })
        .collect()
}

fn grep(root: &str, call: &str, pattern: &str) -> String {
    let args: Vec<String> = [
        "claude",
        "after-tool",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let payload = json!({"tool_name": "Grep", "tool_input": {"pattern": pattern},
        "tool_use_id": call, "session_id": "S1", "cwd": root});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    wire.stdout
}

/// Run `work(n)` for every n at once and collect the results in order.
fn parallel<T: Send>(work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    std::thread::scope(|scope| {
        let work = &work;
        let handles: Vec<_> = (0..PARALLEL)
            .map(|n| scope.spawn(move || work(n)))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

fn database(repo: &Repo) -> std::path::PathBuf {
    craft_platform::state::shared(Path::new(repo.path()), "intelligence", true)
        .unwrap()
        .join("project.sqlite")
}

/// The store held alone, as a refresh holds it. A process another test starts at that moment
/// can keep a finished lookup's lock open until it runs its own program, so this waits.
fn hold(database: &Path) -> std::fs::File {
    craft_platform::repository::database_guard_within(database, Duration::from_secs(10)).unwrap()
}

#[test]
fn lookups_over_an_unchanged_index_run_in_parallel() {
    let repo = project("lookup-parallel");
    let root = repo.path();
    // The first lookup indexes the project.
    assert_eq!(
        callers(&locate(root, "p.Store0.save0(long)")),
        ["p/Use0.java:4"]
    );
    for _ in 0..3 {
        let found = parallel(|n| callers(&locate(root, &format!("p.Store{n}.save{n}(long)"))));
        for (n, found) in found.iter().enumerate() {
            assert_eq!(found, &[format!("p/Use{n}.java:4")]);
        }
    }
    let answers = parallel(|n| grep(root, &format!("c{n}"), &format!("save{n}")));
    for (n, answer) in answers.iter().enumerate() {
        assert!(answer.contains(ANSWERED), "search {n}: {answer}");
        assert!(
            answer.contains(&format!("Use{n}.java")),
            "search {n}: {answer}"
        );
    }
}

#[test]
fn a_lookup_waits_for_a_refresh_writing_the_store_and_reads_its_result() {
    let repo = project("lookup-refreshing");
    let root = repo.path();
    assert_eq!(
        callers(&locate(root, "p.Store1.save1(long)")),
        ["p/Use1.java:4"]
    );
    let database = database(&repo);

    // A refresh holding the store past a lookup's wait: the lookup names it as the cause.
    let refreshing = hold(&database);
    let outcome = locate(root, "p.Store1.save1(long)");
    assert_ne!(outcome.exit_code, 0);
    assert!(
        outcome
            .stderr
            .contains("another Craft process is refreshing the index"),
        "{}",
        outcome.stderr
    );
    drop(refreshing);

    // A source changes; a refresh writes the store while lookups start. Each waits for it, then
    // answers from the refreshed store, one of them writing the change; one still waiting
    // when its wait is spent says the index is being refreshed. None answers from before.
    repo.write(
        "p/Again.java",
        "package p;\nclass Again {\n  long twice(Store1 s) {\n    return s.save1(20);\n  }\n}\n",
    );
    let refreshing = hold(&database);
    let outcomes = std::thread::scope(|scope| {
        let lookups: Vec<_> = (0..PARALLEL)
            .map(|_| scope.spawn(|| locate(root, "p.Store1.save1(long)")))
            .collect();
        std::thread::sleep(Duration::from_millis(100));
        drop(refreshing);
        lookups
            .into_iter()
            .map(|l| l.join().unwrap())
            .collect::<Vec<_>>()
    });
    let mut answered = 0;
    for outcome in &outcomes {
        if outcome.exit_code == 0 {
            assert_eq!(callers(outcome), ["p/Again.java:4", "p/Use1.java:4"]);
            answered += 1;
        } else {
            assert!(
                outcome.stderr.contains("refreshing the index"),
                "{}",
                outcome.stderr
            );
        }
    }
    assert!(answered > 0);
}
