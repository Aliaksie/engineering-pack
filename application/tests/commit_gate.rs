//! An agent's `git commit` waits for the declared commit-stage checks: the hook refuses it
//! while a check covering a changed file has not passed on the current files in a
//! `craft check` run of the session, and names that command. The hook runs no check itself.
mod support;
use serde_json::json;
use support::Repo;

/// `git diff --check` fails on trailing whitespace in a changed line: a check whose result
/// the test sets by what it writes, on every platform CI runs.
const PROJECT: &str = r#"{"formatVersion":1,
  "modules":[{"name":"api","path":"api","checks":[{"command":"git","args":["diff","--check"],"id":"api-whitespace"}]}]}"#;

/// The Claude hook's answer to a shell command: whether it holds the command, and what it said.
fn before(repo: &Repo, command: &str) -> (bool, String) {
    let payload = json!({"session_id": "S1", "cwd": repo.path(), "tool_name": "Bash",
        "tool_input": {"command": command}});
    let args: Vec<String> = [
        "claude",
        "before-tool",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    let held = wire.stdout.contains(r#""permissionDecision":"deny""#);
    (held, wire.stdout)
}

/// `craft check` for the session: its result (a failed check exits non-zero).
fn check(repo: &Repo) -> &'static str {
    match repo.cli(&["check", "--session", "S1", "--json"]) {
        Ok(report) => {
            assert_eq!(report["result"], "passed", "{report}");
            "passed"
        }
        Err(_) => "failed",
    }
}

#[test]
fn a_commit_waits_until_the_covering_check_passed_on_the_current_files() {
    let repo = Repo::new(
        "commit-gate",
        &[
            (".craft/project.json", PROJECT),
            ("api/a.txt", "a\n"),
            ("docs/a.md", "a\n"),
        ],
    );
    let commit = "git commit -am 'feat: x'";
    assert!(!before(&repo, commit).0, "nothing changed");

    repo.write("docs/a.md", "b\n");
    assert!(!before(&repo, commit).0, "no check covers docs");

    repo.write("api/a.txt", "b \n");
    let (held, said) = before(&repo, commit);
    assert!(held, "{said}");
    assert!(said.contains("api-whitespace"), "{said}");
    assert!(
        said.contains("craft check --stage commit --session S1"),
        "{said}"
    );
    // Other commands are not held.
    assert!(!before(&repo, "git status").0);

    assert_eq!(check(&repo), "failed");
    let (held, said) = before(&repo, commit);
    assert!(held);
    assert!(said.contains("api-whitespace did not pass"), "{said}");

    // Fixed but not run again: the passed run must be on these files.
    repo.write("api/a.txt", "b\n");
    assert!(before(&repo, commit).0);
    assert_eq!(check(&repo), "passed");
    let (held, said) = before(&repo, commit);
    assert!(!held, "{said}");

    // Changed again after the passing run.
    repo.write("api/a.txt", "c\n");
    assert!(before(&repo, commit).0);
}

#[test]
fn the_gate_is_off_with_its_switch_or_without_running_checks() {
    for routing in [r#"{"commitGate":false}"#, r#"{"projectChecks":false}"#] {
        let project = PROJECT.replacen(
            r#"{"formatVersion":1,"#,
            &format!(r#"{{"formatVersion":1,"routing":{routing},"#),
            1,
        );
        let repo = Repo::new(
            "commit-gate-off",
            &[(".craft/project.json", &project), ("api/a.txt", "a\n")],
        );
        repo.write("api/a.txt", "b \n");
        let (held, said) = before(&repo, "git commit -am 'feat: x'");
        assert!(!held, "{routing}: {said}");
    }
}

#[test]
fn staging_after_a_passing_run_does_not_hold_a_commit_of_the_same_content() {
    let repo = Repo::new(
        "commit-gate-staged",
        &[(".craft/project.json", PROJECT), ("api/a.txt", "a\n")],
    );
    let combined = "git add -A && git commit -F msg.txt";
    repo.write("api/a.txt", "b\n");
    repo.write("api/new.txt", "n\n");
    assert_eq!(check(&repo), "passed");
    assert!(!before(&repo, combined).0, "checked as it stands");

    // An earlier attempt staged everything and its commit failed: the index changed, the
    // content did not.
    repo.git(&["add", "-A"]);
    let (held, said) = before(&repo, combined);
    assert!(!held, "staged since the run: {said}");
    assert!(!before(&repo, "git commit -m x").0);

    // Content the run never saw is still held, staged or not.
    repo.write("api/a.txt", "c\n");
    assert!(before(&repo, combined).0);
    repo.git(&["add", "-A"]);
    assert!(before(&repo, combined).0);
}

#[test]
fn a_commit_that_leaves_checked_content_out_waits_for_a_run_on_what_it_takes() {
    let repo = Repo::new(
        "commit-gate-partial",
        &[
            (".craft/project.json", PROJECT),
            ("api/a.txt", "a\n"),
            ("api/b.txt", "b\n"),
        ],
    );
    repo.write("api/a.txt", "a2\n");
    repo.write("api/b.txt", "b2\n");
    assert_eq!(check(&repo), "passed");
    // Only one of the checked files is staged: the commit is not the checked tree.
    repo.git(&["add", "api/a.txt"]);
    assert!(before(&repo, "git commit -m x").0);
    // A new untracked file stays out of the commit as well.
    repo.git(&["add", "api/b.txt"]);
    repo.write("api/c.txt", "c\n");
    assert!(before(&repo, "git commit -m x").0);
}

#[test]
fn a_commit_in_another_repository_is_not_held() {
    let repo = Repo::new(
        "commit-gate-elsewhere",
        &[(".craft/project.json", PROJECT), ("api/a.txt", "a\n")],
    );
    let other = Repo::new("commit-gate-other", &[("a.txt", "a\n")]);
    repo.write("api/a.txt", "b \n");
    // As a Bash command names it: unquoted with forward slashes, or quoted as it is.
    let native = other.path().to_string();
    let elsewhere = native.replace('\\', "/");
    for command in [
        format!("cd {elsewhere} && git add -A && git commit -m x"),
        format!("git -C {elsewhere} commit -am x"),
        format!("cd \"{native}\" && git commit -m x"),
        // Forms agents use to set up a scratch repository.
        format!("cd {elsewhere} && git init -q && git add -A && git commit -qm init"),
        format!("S={elsewhere}; mkdir -p $S/r && cd $S/r && git init && git commit -m x"),
        format!("S={elsewhere}\ncp -R api $S && (cd $S && git init -q && git commit -qm x) && ls"),
        format!("cd {elsewhere} && printf 'ping() {{}}' > a.txt && git commit -am x"),
    ] {
        let (held, said) = before(&repo, &command);
        assert!(!held, "{command}: {said}");
    }
    // The project's own commits are held wherever they start from.
    let project = repo.path().replace('\\', "/");
    let worktree = format!("{elsewhere}/project-worktree");
    repo.git(&["worktree", "add", "-q", "--detach", &worktree]);
    for command in [
        "git commit -am x".to_string(),
        "cd api && git commit -am x".to_string(),
        format!("cd {elsewhere} && git -C {project} commit -am x"),
        format!("cd {elsewhere} && cd {project}/api && git commit -am x"),
        // A directory the text does not name could be the project's.
        "cd $CRAFT_TEST_UNSET_DIRECTORY && git commit -am x".to_string(),
        format!("(cd {elsewhere}) && git commit -am x"),
        format!("S={elsewhere}; (cd $S && git commit -m x); git commit -am x"),
        format!("S={elsewhere}; S={project}; cd $S && git commit -am x"),
        format!("cd {elsewhere}; S={project} && cd $S && git commit -am x"),
        "cd $(git rev-parse --show-toplevel) && git commit -am x".to_string(),
        // Another worktree of the project's repository.
        format!("W={worktree}; cd $W; git commit -am 'fix(api): x'"),
    ] {
        let (held, said) = before(&repo, &command);
        assert!(held, "{command}: {said}");
    }
}

#[test]
fn a_commit_that_runs_only_after_craft_check_passes_is_not_held() {
    let repo = Repo::new(
        "commit-gate-chained",
        &[(".craft/project.json", PROJECT), ("api/a.txt", "a\n")],
    );
    repo.write("api/a.txt", "b \n");
    for command in [
        "craft check --stage commit --session S1 && git commit -am x",
        "/opt/craft/support/craft check && git add -A && git commit -m x",
    ] {
        let (held, said) = before(&repo, command);
        assert!(!held, "{command}: {said}");
    }
    // A check whose failure would not stop the commit, or that checks less than it takes.
    for command in [
        "craft check --session S1; git commit -am x",
        "craft check --stage step && git commit -am x",
        "craft check --file api/a.txt && git commit -am x",
    ] {
        let (held, said) = before(&repo, command);
        assert!(held, "{command}: {said}");
    }
}
