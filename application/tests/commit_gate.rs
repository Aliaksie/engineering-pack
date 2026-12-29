//! An agent's `git commit` waits for the declared commit-stage checks: the hook refuses it
//! while a check covering a changed file has not passed on the current files in a
//! `craft check` run of the session, and names that command. The hook runs no check itself.
mod support;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};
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
    ] {
        let (held, said) = before(&repo, &command);
        assert!(held, "{command}: {said}");
    }
    // Another worktree of the project's repository is judged on its own files.
    let command = format!("W={worktree}; cd $W; git commit -am 'fix(api): x'");
    assert!(!before(&repo, &command).0, "nothing changed there");
    std::fs::write(format!("{worktree}/api/a.txt"), "b \n").unwrap();
    assert!(before(&repo, &command).0);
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

/// A module check on the changed files and one on the whole module, and a standard's command.
const NAMED: &str = r#"{"formatVersion":1,
  "modules":[{"name":"api","path":"api","checks":[
    {"command":"git","args":["diff","--check","--","{changedFiles}"],"id":"files"},
    {"command":"git","args":["--version"],"id":"module"}]}],
  "standards":[{"id":"lint","summary":"Lint","run":{"command":"git","args":["--version"]},
    "scope":{"paths":["api/"]}}]}"#;

/// `craft check` of the named files only, with the count each check left out.
fn check_named(repo: &Repo, files: &[&str]) -> Vec<(String, u64)> {
    let mut args = vec!["check", "--session", "S1", "--json"];
    for file in files {
        args.extend(["--file", file]);
    }
    let report = repo.cli(&args).unwrap();
    let checks = report["checks"].as_array().unwrap().iter();
    checks
        .map(|check| {
            let left = check["leftOut"]["count"].as_u64().unwrap();
            (check["id"].as_str().unwrap().to_owned(), left)
        })
        .collect()
}

#[test]
fn a_check_of_named_files_lets_a_commit_through_only_when_it_named_every_covered_one() {
    let files = [
        (".craft/project.json", NAMED),
        ("api/good.txt", "a\n"),
        ("api/other.txt", "a\n"),
        ("docs/a.md", "a\n"),
    ];
    let repo = Repo::new("gate-named", &files);
    repo.write("api/good.txt", "b\n");
    repo.write("api/other.txt", "b \n");
    repo.write("docs/a.md", "b\n");
    let commit = "git commit -am x";
    for (_, left) in check_named(&repo, &["api/good.txt"]) {
        assert_eq!(left, 1);
    }
    let (held, said) = before(&repo, commit);
    assert!(held);
    for part in [
        "left out changed files",
        "files did not read api/other.txt",
        "without --file",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // Every covered file named, one no check covers left out: a full run.
    repo.write("api/other.txt", "b\n");
    let ran = check_named(&repo, &["api/good.txt", "./api/other.txt"]);
    assert_eq!(ran.len(), 3);
    assert!(ran.iter().all(|(_, left)| *left == 0), "{ran:?}");
    assert!(!before(&repo, commit).0);
    // A later run of fewer files takes nothing from the full one on the same content.
    check_named(&repo, &["api/good.txt"]);
    assert!(!before(&repo, commit).0);
}

#[test]
fn a_run_stored_without_what_it_took_does_not_let_a_commit_through() {
    let repo = Repo::new(
        "gate-earlier-run",
        &[(".craft/project.json", PROJECT), ("api/a.txt", "a\n")],
    );
    repo.write("api/a.txt", "b\n");
    assert_eq!(check(&repo), "passed");
    let file = craft_platform::state::file(
        std::path::Path::new(repo.path()),
        "check-runs.json",
        false,
        Some("S1"),
    )
    .unwrap();
    let mut history: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    history["runs"][0]["checks"][0]
        .as_object_mut()
        .unwrap()
        .remove("leftOut");
    std::fs::write(&file, history.to_string()).unwrap();
    assert!(before(&repo, "git commit -am x").0);
}

#[test]
fn a_file_changed_after_it_was_staged_holds_a_commit_that_takes_it_as_staged() {
    let repo = Repo::new(
        "gate-partly",
        &[
            (".craft/project.json", PROJECT),
            ("api/a.txt", "a\n"),
            ("api/b.txt", "b\n"),
            ("api/gone.txt", "g\n"),
            ("docs/a.md", "a\n"),
        ],
    );
    // The failing content is staged, the corrected one is what the check reads.
    repo.write("api/a.txt", "bad \n");
    repo.git(&["add", "api/a.txt"]);
    repo.write("api/a.txt", "good\n");
    assert_eq!(check(&repo), "passed");
    for command in [
        "git commit -m x",
        "git commit -m x 2>&1 | tail -3",
        "git add docs && git commit -m x",
        "git commit -m x && git add -A",
        "craft check --stage commit && git commit -m x",
    ] {
        let (held, said) = before(&repo, command);
        assert!(held, "{command}");
        assert!(
            said.contains("api/a.txt changed after being staged"),
            "{command}: {said}"
        );
        assert!(said.contains("git add"), "{said}");
    }
    for command in [
        "git commit -am x",
        "git commit --all -m x",
        "git add -A && git commit -m x",
        "git add api/a.txt && git commit -m x",
        "cd api && git add . && git commit -m x",
        "git commit -m x api/a.txt",
    ] {
        let (held, said) = before(&repo, command);
        assert!(!held, "{command}: {said}");
    }
    repo.git(&["add", "-A"]);
    assert!(!before(&repo, "git commit -m x").0);

    // Files the same in the index and the working tree, others left out of the commit.
    repo.write("docs/a.md", "staged\n");
    repo.git(&["add", "docs/a.md"]);
    repo.write("docs/a.md", "later\n");
    repo.write("api/b.txt", "unstaged\n");
    assert_eq!(check(&repo), "passed");
    let (held, said) = before(&repo, "git commit -m x");
    assert!(!held, "{said}");

    // Staged as deleted and still there: the check read a file the commit removes.
    repo.git(&["rm", "-q", "--cached", "api/gone.txt"]);
    assert_eq!(check(&repo), "passed");
    let (held, said) = before(&repo, "git commit -am x");
    assert!(held && said.contains("api/gone.txt"), "{said}");
    // Deleted in both places, nothing differs.
    std::fs::remove_file(std::path::Path::new(repo.path()).join("api/gone.txt")).unwrap();
    assert_eq!(check(&repo), "passed");
    let (held, said) = before(&repo, "git commit -m x");
    assert!(!held, "{said}");
}

/// The Claude hook as the host runs it for a session opened in `opened`, its shell in `cwd`:
/// what it said to hold `command`, `None` to let it through.
fn held(opened: &str, cwd: &str, command: &str, workdir: Option<&str>) -> Option<String> {
    let mut payload = json!({"session_id": "S1", "cwd": cwd, "tool_name": "Bash",
        "tool_input": {"command": command}});
    if let Some(workdir) = workdir {
        payload["tool_input"]["workdir"] = json!(workdir);
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_craft"))
        .args(["hook", "claude", "before-tool"])
        .args(["--package", "craft-delivery", "--handler", "deliver"])
        .env("CLAUDE_PROJECT_DIR", opened)
        .env_remove("CRAFT_PACKAGE_ROOT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let said: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let said = &said["hookSpecificOutput"];
    (said["permissionDecision"] == "deny").then(|| {
        said["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .to_owned()
    })
}

/// `craft check` of the project at `root` for the session, and the ids it ran.
fn check_at(root: &str) -> Vec<String> {
    let args = ["check", "--root", root, "--session", "S1", "--json"].map(str::to_owned);
    let outcome = craft_application::cli::run_structured(&args);
    assert_eq!(outcome.exit_code, 0, "{}{}", outcome.stdout, outcome.stderr);
    let report: Value = serde_json::from_str(&outcome.stdout).unwrap();
    let checks = report["checks"].as_array().into_iter().flatten();
    checks
        .map(|check| check["id"].as_str().unwrap().to_owned())
        .collect()
}

/// As the refusal and a Bash command spell a path.
fn slashed(path: &str) -> String {
    path.replace('\\', "/")
}

/// A linked worktree of `repo` in a folder with a space in its name, outside the project.
/// The folder is removed with `home`.
fn worktree(repo: &Repo, home: &Repo) -> String {
    let path = format!("{}/work tree", slashed(home.path()));
    repo.git(&["worktree", "add", "-q", "--detach", &path]);
    path
}

fn write(folder: &str, file: &str, text: &str) {
    std::fs::write(format!("{folder}/{file}"), text).unwrap();
}

/// Ways a commit names the worktree `tree` from a session in `main`: the shell's
/// directory, the command, and the call's own folder.
fn namings<'a>(main: &'a str, tree: &'a str) -> [(&'a str, String, Option<&'a str>); 5] {
    let commit = "git commit -am x".to_owned();
    [
        (main, format!("cd \"{tree}\" && {commit}"), None),
        (main, format!("git -C \"{tree}\" commit -am x"), None),
        (tree, commit.clone(), None),
        (main, commit, Some(tree)),
        (
            main,
            format!("W='{tree}'; cd \"$W\" && git commit -am x"),
            None,
        ),
    ]
}

#[test]
fn a_worktree_commit_is_judged_on_the_worktree() {
    let repo = Repo::new(
        "gate-tree",
        &[(".craft/project.json", PROJECT), ("api/a.txt", "a\n")],
    );
    let home = Repo::bare("gate-tree-home");
    let tree = worktree(&repo, &home);
    let main = repo.path();
    // The worktree changed and unchecked, the main checkout clean: held.
    write(&tree, "api/a.txt", "b\n");
    for (cwd, command, workdir) in namings(main, &tree) {
        let said = held(main, cwd, &command, workdir).expect(&command);
        let named = format!("craft check --stage commit --session S1 --root \"{tree}\"");
        assert!(said.contains(&named), "{command}: {said}");
    }
    // Checked there, the main checkout changed and unchecked: goes through.
    assert_eq!(check_at(&tree), ["api-whitespace"]);
    repo.write("api/a.txt", "other \n");
    for (cwd, command, workdir) in namings(main, &tree) {
        assert_eq!(held(main, cwd, &command, workdir), None, "{command}");
    }
    // A commit in the main checkout is judged there, also from a shell in the worktree.
    let back = format!("cd \"{}\" && git commit -am x", slashed(main));
    for (cwd, command) in [(main, "git commit -am x"), (&*tree, &*back)] {
        let said = held(main, cwd, command, None).expect(command);
        assert_eq!(said.contains("--root"), cwd != main, "{said}");
    }
    // So is one whose directory the text does not name.
    assert!(held(main, main, "cd $CRAFT_TEST_UNSET && git commit -m x", None).is_some());
    // And from a session opened in the worktree.
    assert!(held(&tree, &tree, &back, None).is_some());
    assert_eq!(held(&tree, &tree, "git commit -am x", None), None);
    // A command committing in both checkouts satisfies each.
    let both = format!("git commit -am x && git -C \"{tree}\" commit -am y");
    assert!(held(main, main, &both, None).is_some());
    repo.write("api/a.txt", "other\n");
    assert_eq!(check_at(main), ["api-whitespace"]);
    assert_eq!(held(main, main, &both, None), None);
    write(&tree, "api/a.txt", "c\n");
    assert!(held(main, main, &both, None).is_some());
    assert_eq!(held(main, main, "git commit -am x", None), None);
    let chained = format!("cd \"{tree}\" && craft check && git commit -am x");
    assert_eq!(held(main, main, &chained, None), None);
}

#[test]
fn a_worktree_without_checks_of_its_own_takes_the_main_checkouts() {
    let off = r#"{"formatVersion":1,"routing":{"commitGate":false}}"#;
    let no_run = PROJECT.replacen(
        r#"{"formatVersion":1,"#,
        r#"{"formatVersion":1,"routing":{"projectChecks":false},"#,
        1,
    );
    for own in [
        None,
        Some(off),
        Some(&*no_run),
        Some(r#"{"formatVersion":1}"#),
    ] {
        let repo = Repo::new("gate-own", &[("api/a.txt", "a\n")]);
        let home = Repo::bare("gate-own-home");
        let tree = worktree(&repo, &home);
        // Not committed: the main checkout has the file, the worktree only its own.
        repo.write(".craft/project.json", PROJECT);
        if let Some(own) = own {
            std::fs::create_dir_all(format!("{tree}/.craft")).unwrap();
            write(&tree, ".craft/project.json", own);
        }
        write(&tree, "api/a.txt", "b\n");
        let command = format!("git -C \"{tree}\" commit -am x");
        assert!(
            held(repo.path(), repo.path(), &command, None).is_some(),
            "{own:?}"
        );
        assert_eq!(check_at(&tree), ["api-whitespace"], "{own:?}");
        assert_eq!(
            held(repo.path(), repo.path(), &command, None),
            None,
            "{own:?}"
        );
    }
}

#[test]
fn a_worktrees_own_checks_apply_to_it() {
    let repo = Repo::new(
        "gate-branch",
        &[(".craft/project.json", PROJECT), ("api/a.txt", "a\n")],
    );
    let home = Repo::bare("gate-branch-home");
    let tree = worktree(&repo, &home);
    let own = PROJECT.replace("api-whitespace", "branch-whitespace");
    write(&tree, ".craft/project.json", &own);
    write(&tree, "api/a.txt", "b\n");
    let command = format!("git -C \"{tree}\" commit -am x");
    let said = held(repo.path(), repo.path(), &command, None).unwrap();
    assert!(said.contains("branch-whitespace"), "{said}");
    assert_eq!(check_at(&tree), ["branch-whitespace"]);
    assert_eq!(held(repo.path(), repo.path(), &command, None), None);
}

#[test]
fn a_project_below_the_top_is_judged_in_the_same_folder_of_the_worktree() {
    let repo = Repo::new(
        "gate-below",
        &[
            ("web/.craft/project.json", PROJECT),
            ("web/api/a.txt", "a\n"),
        ],
    );
    let home = Repo::bare("gate-below-home");
    let tree = worktree(&repo, &home);
    let project = format!("{}/web", slashed(repo.path()));
    write(&tree, "web/api/a.txt", "b\n");
    let command = format!("git -C \"{tree}\" commit -am x");
    // A branch without the project's folder, removed there or never made, has nowhere to run
    // a check: its commit is not held.
    repo.git(&["-C", &tree, "rm", "-rqf", "web"]);
    assert_eq!(held(&project, &project, &command, None), None);
    repo.git(&["-C", &tree, "checkout", "-q", "HEAD", "--", "web"]);
    write(&tree, "web/api/a.txt", "b\n");
    let said = held(&project, &project, &command, None).unwrap();
    assert!(said.contains(&format!("--root \"{tree}/web\"")), "{said}");
    assert_eq!(check_at(&format!("{tree}/web")), ["api-whitespace"]);
    assert_eq!(held(&project, &project, &command, None), None);
    // Removed after a check ran there: only Craft's records keep the folder.
    repo.git(&["-C", &tree, "rm", "-rqf", "web"]);
    assert!(std::path::Path::new(&format!("{tree}/web/.craft")).is_dir());
    assert_eq!(held(&project, &project, &command, None), None);
}
