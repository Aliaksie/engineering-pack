//! Lookups answer for the working tree as it is now: after an edit, an untracked file, a moved
//! or deleted declaration, a branch switch and in a sibling or nested worktree. Each answer
//! equals a clean rebuild of the same tree, every cited line matches its file, and a checkout
//! never cites another's files. A search the model runs in another checkout is not answered
//! from this one's index.
mod support;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::Repo;

const ANSWERED: &str = "Project Intelligence for the search just run";

const CALLER: &str = "package app;\nclass C {\n  void go(A a) {\n    a.ping();\n  }\n}\n";

/// One structural lookup through the public command, refreshing the index first.
fn lookup(dir: &Path, ask: &str, value: &str) -> Value {
    let argv: Vec<String> = ["locate", "--root", dir.to_str().unwrap()]
        .into_iter()
        .map(str::to_string)
        .chain([format!("--{ask}"), value.to_string()])
        .collect();
    let outcome = craft_application::cli::run_structured(&argv);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    serde_json::from_str(&outcome.stdout).unwrap()
}

/// Every path an answer cites: index rows and literal matches of the sources it did not cover.
fn cited(result: &Value) -> Vec<(String, u64, String)> {
    let rows = result["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let line = row["line"].as_u64().unwrap();
            (
                row["path"].as_str().unwrap().to_string(),
                line,
                row["excerpt"].as_str().unwrap().to_string(),
            )
        });
    let literal = ["gapSearch", "matches"];
    let searched = if result.get("gapSearch").is_some() {
        &result[literal[0]][literal[1]]
    } else {
        &result["matches"]
    };
    let matches = searched.as_array().into_iter().flatten().map(|found| {
        (
            found["path"].as_str().unwrap().to_string(),
            found["line"].as_u64().unwrap(),
            found["text"].as_str().unwrap().to_string(),
        )
    });
    let mut cited: Vec<_> = rows.chain(matches).collect();
    cited.sort();
    cited
}

/// What an answer says, independent of when the index was built: its route and its citations
/// with their container and basis.
fn normalized(result: &Value) -> Value {
    let mut rows: Vec<String> = result["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            format!(
                "{}:{} in {} [{} {}]: {}",
                row["path"].as_str().unwrap(),
                row["line"],
                row["container"]["name"].as_str().unwrap_or("-"),
                row["basis"].as_str().unwrap_or("-"),
                row["kind"].as_str().unwrap_or("-"),
                row["excerpt"].as_str().unwrap()
            )
        })
        .collect();
    rows.sort();
    json!({"route": result["route"], "rows": rows, "cited": cited(result)})
}

/// Every citation names a line of the file as it is now in `dir`.
fn current(dir: &Path, result: &Value) {
    for (path, line, text) in cited(result) {
        let file = fs::read_to_string(dir.join(&path))
            .unwrap_or_else(|_| panic!("{path} is cited but not in {}", dir.display()));
        let actual = file.lines().nth(line as usize - 1).unwrap_or_default();
        assert!(
            actual.contains(text.trim()),
            "stale citation {path}:{line}: `{text}`, the file says `{actual}`"
        );
    }
}

/// The lookup after a change, against a clean rebuild of the same tree: the incremental index
/// answers exactly as a fresh one does, and every line it cites is current. The incremental
/// store is kept for the next change.
fn oracle(dir: &Path, ask: &str, value: &str) -> Value {
    let incremental = lookup(dir, ask, value);
    current(dir, &incremental);
    let store = craft_platform::state::shared(dir, "intelligence", false).unwrap();
    let kept = store.with_extension("kept");
    fs::rename(&store, &kept).unwrap();
    let clean = lookup(dir, ask, value);
    fs::remove_dir_all(&store).unwrap();
    fs::rename(&kept, &store).unwrap();
    assert_eq!(
        normalized(&incremental),
        normalized(&clean),
        "{ask} {value} in {}: the incremental index differs from a clean rebuild",
        dir.display()
    );
    incremental
}

/// Both lookup directions after a change.
fn both(dir: &Path) -> (Value, Value) {
    (
        oracle(dir, "callers", "ping"),
        oracle(dir, "declaration", "ping"),
    )
}

fn paths(result: &Value) -> Vec<String> {
    cited(result).into_iter().map(|(path, _, _)| path).collect()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// An after-search hook in `cwd`; its stdout.
fn search_hook(cwd: &Path, call: &str, input: Value) -> String {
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
    let payload = json!({"session_id": "S1", "cwd": cwd, "tool_use_id": call,
        "tool_name": input["tool"], "tool_input": input["input"],
        "tool_response": {"stdout": "", "stderr": ""}});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    wire.stdout
}

fn grep(cwd: &Path, call: &str, path: Option<&Path>) -> String {
    let mut input = json!({"pattern": "ping"});
    if let Some(path) = path {
        input["path"] = json!(path);
    }
    search_hook(cwd, call, json!({"tool": "Grep", "input": input}))
}

fn bash(cwd: &Path, call: &str, command: &str) -> String {
    search_hook(
        cwd,
        call,
        json!({"tool": "Bash", "input": {"command": command}}),
    )
}

/// The rows of an answered search, retried while a slow runner's refresh runs out of time.
/// Each window delivers an answer once, so every checkout is asked once.
fn answered(search: impl Fn(usize) -> String) -> Vec<String> {
    let said = (0..20)
        .map(search)
        .find(|said| said.contains(ANSWERED))
        .expect("an answered search");
    let context: Value = serde_json::from_str(&said).unwrap();
    let text = context["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    let answer: Value = serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap();
    serde_json::from_value(answer["rows"].clone()).unwrap()
}

fn skipped(root: &Path, reason: &str) -> u64 {
    let file = craft_platform::state::file(root, "delivered.json", false, Some("S1")).unwrap();
    let record: Value =
        fs::read_to_string(file).map_or(Value::Null, |text| serde_json::from_str(&text).unwrap());
    craft_engine::session::delivered::searches(&record)["reasons"][reason]
        .as_u64()
        .unwrap_or(0)
}

#[test]
fn lookups_follow_the_working_tree_and_keep_to_their_checkout() {
    let repo = Repo::new(
        "lookup-checkouts",
        &[
            (
                "src/A.java",
                "package app;\nclass A {\n  void ping() {}\n}\n",
            ),
            ("src/C.java", CALLER),
        ],
    );
    repo.write(".craft/telemetry.json", r#"{"local":false}"#);
    let root = repo.root.clone();
    let (callers, declaration) = both(&root);
    assert_eq!(normalized(&callers)["rows"].as_array().unwrap().len(), 1);
    assert_eq!(paths(&declaration), ["src/A.java"]);

    // An edit adds a caller; only the edited source is read again.
    write(
        &root,
        "src/C.java",
        "package app;\nclass C {\n  void go(A a) {\n    a.ping();\n  }\n  void again(A a) {\n    a.ping();\n  }\n}\n",
    );
    let callers = oracle(&root, "callers", "ping");
    assert_eq!(callers["refresh"]["changed"], 1, "{}", callers["refresh"]);
    assert!(
        normalized(&callers)["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row.as_str().unwrap().starts_with("src/C.java:7 in again"))
    );

    // An untracked file with a caller.
    write(
        &root,
        "src/D.java",
        "package app;\nclass D {\n  void d(A a) { a.ping(); }\n}\n",
    );
    let callers = oracle(&root, "callers", "ping");
    assert!(paths(&callers).contains(&"src/D.java".to_string()));

    // A second implementation of the name, then the first moves to another package and the
    // second is deleted; the callers never change.
    write(
        &root,
        "src/B.java",
        "package app;\nclass B {\n  void ping() {}\n}\n",
    );
    let (_, declaration) = both(&root);
    assert_eq!(paths(&declaration), ["src/A.java", "src/B.java"]);
    fs::create_dir_all(root.join("lib")).unwrap();
    fs::rename(root.join("src/A.java"), root.join("lib/A.java")).unwrap();
    let (_, declaration) = both(&root);
    assert_eq!(paths(&declaration), ["lib/A.java", "src/B.java"]);
    fs::remove_file(root.join("src/B.java")).unwrap();
    let (_, declaration) = both(&root);
    assert_eq!(paths(&declaration), ["lib/A.java"]);

    // An import changes in a file that calls nothing.
    write(
        &root,
        "src/E.java",
        "package app;\nimport lib.A;\nclass E {}\n",
    );
    oracle(&root, "imports", "lib.A");
    write(
        &root,
        "src/E.java",
        "package app;\nimport lib.Other;\nclass E {}\n",
    );
    oracle(&root, "imports", "lib.A");

    // An exclusion the project declares leaves the caller out entirely.
    repo.write(
        ".craft/project.json",
        r#"{"formatVersion":1,"evidence":{"exclude":["src/D.java"]}}"#,
    );
    let callers = oracle(&root, "callers", "ping");
    assert!(!paths(&callers).contains(&"src/D.java".to_string()));

    // A secret file, a source that does not parse and, on Unix, a link to a source outside the
    // tree: nothing stale, nothing secret and nothing outside is cited.
    write(&root, ".env", "PING=ping()\n");
    write(
        &root,
        "src/Broken.java",
        "package app;\nclass Broken {\n  void b(A a) { a.ping();\n",
    );
    #[cfg(unix)]
    {
        let outside = root.with_extension("inputs");
        write(
            &outside,
            "X.java",
            "class X {\n  void x(A a) { a.ping(); }\n}\n",
        );
        std::os::unix::fs::symlink(outside.join("X.java"), root.join("src/X.java")).unwrap();
    }
    let (callers, declaration) = both(&root);
    for result in [&callers, &declaration] {
        let cited = paths(result);
        assert!(
            !cited
                .iter()
                .any(|path| path == ".env" || path == "src/X.java"),
            "{cited:?}"
        );
    }
    for file in [
        ".env",
        "src/Broken.java",
        "src/X.java",
        ".craft/project.json",
    ] {
        let _ = fs::remove_file(root.join(file));
    }

    // A branch switch: the other branch calls the name from another method.
    git(&root, &["add", "-A", "--", "src", "lib"]);
    git(&root, &["commit", "-qm", "callers"]);
    let main = git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&root, &["switch", "-qc", "other"]);
    write(
        &root,
        "src/C.java",
        "package app;\nclass C {\n  void elsewhere(A a) {\n\n    a.ping();\n  }\n}\n",
    );
    git(&root, &["commit", "-qam", "elsewhere"]);
    let callers = oracle(&root, "callers", "ping");
    let rows = normalized(&callers)["rows"].to_string();
    assert!(
        rows.contains("src/C.java:5 in elsewhere") && !rows.contains("in go"),
        "{rows}"
    );
    git(&root, &["switch", "-q", &main]);
    let callers = oracle(&root, "callers", "ping");
    let rows = normalized(&callers)["rows"].to_string();
    assert!(
        rows.contains("in go") && !rows.contains("elsewhere"),
        "{rows}"
    );

    // Sibling worktrees with different callers at the same relative path: each answers for
    // its own files. Deleting the caller in one leaves the other's answer alone.
    let sibling = PathBuf::from(format!("{}-sibling", root.display()));
    let _ = fs::remove_dir_all(&sibling);
    git(
        &root,
        &["worktree", "add", "-q", sibling.to_str().unwrap(), "other"],
    );
    let ours = oracle(&root, "callers", "ping");
    let theirs = oracle(&sibling, "callers", "ping");
    assert!(normalized(&ours)["rows"].to_string().contains("in go"));
    assert!(
        normalized(&theirs)["rows"]
            .to_string()
            .contains("in elsewhere")
    );
    write(&sibling, "src/C.java", "package app;\nclass C {\n}\n");
    let theirs = oracle(&sibling, "callers", "ping");
    assert!(!paths(&theirs).contains(&"src/C.java".to_string()));
    let ours = oracle(&root, "callers", "ping");
    assert!(
        normalized(&ours)["rows"]
            .to_string()
            .contains("src/C.java:4 in go")
    );

    // A worktree nested in the project is another checkout: its files are never cited here.
    let nested = root.join("nested");
    git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            nested.to_str().unwrap(),
            "other",
        ],
    );
    let ours = oracle(&root, "callers", "ping");
    assert!(!paths(&ours).iter().any(|path| path.starts_with("nested")));

    // The model's searches. One that reads another checkout from here, by a path or after
    // changing directory, is skipped with its reason before any answer is given, so a wrong
    // answer would show. Searches here, also below the root after a `cd`, are answered from this
    // checkout's index, and a checkout opened on its own answers from its own.
    let elsewhere = [
        grep(&root, "path-sibling", Some(&sibling)),
        grep(&root, "path-nested", Some(&nested.join("src"))),
        bash(
            &root,
            "cd-sibling",
            &format!("cd '{}' && rg -n ping", sibling.display()),
        ),
        bash(&root, "operand-nested", "rg -n ping nested/src"),
        bash(&root, "cd-home", "cd && rg -n ping"),
        // The same through a wrapper or a shell's script.
        bash(
            &root,
            "git-c-sibling",
            &format!("git -C '{}' grep -n ping", sibling.display()),
        ),
        bash(&root, "sudo-nested", "sudo rg -n ping nested/src"),
        bash(
            &root,
            "script-sibling",
            &format!("sh -c \"cd '{}' && rg -n ping\"", sibling.display()),
        ),
    ];
    for said in &elsewhere {
        assert_eq!(said, "", "a search of another checkout gets no answer");
    }
    assert_eq!(skipped(&root, "other-checkout"), 8);
    let here = answered(|n| bash(&root, &format!("here-{n}"), "cd src && rg -n ping ."));
    assert!(here.iter().any(|row| row.contains("in go")), "{here:?}");
    let nested_rows = answered(|n| grep(&nested, &format!("nested-{n}"), None));
    assert!(
        nested_rows.iter().any(|row| row.contains("in elsewhere")),
        "{nested_rows:?}"
    );
    // The same checkout spelled another way, above the shell's folder or through a link to
    // it (as a Windows short name or verbatim prefix would be), is still this checkout.
    bash(&root, "parent", "cd src && rg -n ping ..");
    #[cfg(unix)]
    {
        let link = root.with_extension("link");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&root, &link).unwrap();
        bash(
            &root,
            "linked",
            &format!("cd '{}' && rg -n ping", link.display()),
        );
        grep(&root, "linked-path", Some(&link.join("src")));
        fs::remove_file(&link).unwrap();
        // A link inside the project to another checkout, followed by `..`, reads that
        // checkout's folder, not this one's.
        std::os::unix::fs::symlink(sibling.join("src"), root.join("out")).unwrap();
        assert_eq!(bash(&root, "link-parent", "rg -n ping out/.."), "");
        fs::remove_file(root.join("out")).unwrap();
    }
    #[cfg(unix)]
    assert_eq!(skipped(&root, "other-checkout"), 9);
    #[cfg(not(unix))]
    assert_eq!(skipped(&root, "other-checkout"), 8);

    git(
        &root,
        &["worktree", "remove", "--force", nested.to_str().unwrap()],
    );
    git(
        &root,
        &["worktree", "remove", "--force", sibling.to_str().unwrap()],
    );
}
