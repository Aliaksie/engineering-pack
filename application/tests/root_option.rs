//! `--root` names an existing directory. A missing path or a regular file is refused with
//! the path named and a non-zero exit, before anything is recorded, on every entry point
//! that reads the option; a directory is the project as before.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn craft(cwd: &Path, args: &[&str]) -> Output {
    let home = cwd.join(".home-unused");
    Command::new(env!("CARGO_BIN_EXE_craft"))
        .args(args)
        .current_dir(cwd)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("CRAFT_ORGANIZATION_CONFIG", home.join("none.json"))
        .env("CRAFT_EVIDENCE_WARM", "0")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Every path below `root`, so a refused command can be shown to have written nothing.
fn tree(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            found.push(path);
        }
    }
    found.sort();
    found
}

fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("craft-root-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("notes.txt"), "a file, not a project").unwrap();
    directory
}

/// Each entry point with `--root` in place: the general dispatch, the review commands, the
/// status line and project evidence each read it before their own parsing.
const COMMANDS: &[&[&str]] = &[
    &["standards", "--root", "ROOT"],
    &["plan", "--root", "ROOT"],
    &[
        "review-check",
        "--snapshot",
        "s.json",
        "--review",
        "r.json",
        "--root",
        "ROOT",
    ],
    &[
        "statusline",
        "claude",
        "--package",
        "craft-delivery",
        "--root",
        "ROOT",
    ],
    &["project-evidence", "status", "--root", "ROOT"],
];

fn with_root<'a>(command: &[&'a str], root: &'a str) -> Vec<&'a str> {
    command
        .iter()
        .map(|arg| if *arg == "ROOT" { root } else { arg })
        .collect()
}

#[test]
fn a_missing_root_or_a_file_is_refused_naming_the_path_and_writes_nothing() {
    let cwd = scratch("refused");
    let before = tree(&cwd);
    for command in COMMANDS {
        for (root, reason) in [
            ("missing/project", "no such directory"),
            ("notes.txt", "not a directory"),
        ] {
            let output = craft(&cwd, &with_root(command, root));
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                output.status.code(),
                Some(2),
                "{command:?} {root}: {stderr}"
            );
            assert!(output.stdout.is_empty(), "{command:?} {root}");
            assert_eq!(stderr, format!("--root {root}: {reason}\n"), "{command:?}");
        }
    }
    assert_eq!(
        tree(&cwd),
        before,
        "a refused root leaves the working folder as it was"
    );
    assert!(!cwd.join("missing").exists());
    fs::remove_dir_all(cwd).unwrap();
}

#[test]
fn an_existing_directory_is_the_project() {
    let cwd = scratch("accepted");
    fs::create_dir_all(cwd.join("project/.craft")).unwrap();
    fs::write(
        cwd.join("project/.craft/project.json"),
        r#"{"formatVersion":1,"standards":[{"id":"commits","anchor":"conventional-commits"}]}"#,
    )
    .unwrap();
    let output = craft(&cwd, &["standards", "--root", "project", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(listed["standards"][0]["id"], "commits");
    fs::remove_dir_all(cwd).unwrap();
}
