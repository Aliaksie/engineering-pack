//! Engineering artifacts built from project-owned specifications: decks and the diagrams
//! they draw. The `craft-artifacts` executable runs these commands; `craft` does not carry
//! them or their dependencies.
mod deck;
mod diagram;
mod spec_fields;
mod text_metrics;

use serde_json::json;
use std::path::{Component, Path, PathBuf};

const USAGE: &str = "usage: craft-artifacts deck build <name> [--root <project>] [--json]\n       craft-artifacts version [--json]";

/// What one command printed and how it ended.
pub struct Outcome {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Outcome {
    fn done(stdout: String) -> Self {
        Self {
            exit_code: 0,
            stdout,
            stderr: String::new(),
        }
    }

    fn failed(exit_code: i32, message: &str) -> Self {
        Self {
            exit_code,
            stdout: String::new(),
            stderr: format!("{message}\n"),
        }
    }
}

/// Run one command from its arguments, without the executable name.
pub fn run(args: &[String]) -> Outcome {
    let json = args.iter().any(|arg| arg == "--json");
    let args: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| *arg != "--json")
        .collect();
    match args.as_slice() {
        ["version" | "--version"] => {
            let version = env!("CARGO_PKG_VERSION");
            Outcome::done(if json {
                format!(
                    "{}\n",
                    json!({"name": "craft-artifacts", "version": version})
                )
            } else {
                format!("craft-artifacts {version}\n")
            })
        }
        ["deck", "build", name, rest @ ..] if !name.starts_with('-') => {
            let root = match rest {
                [] => project_root(&absolute(".")),
                ["--root", root] => absolute(root),
                _ => return Outcome::failed(2, USAGE),
            };
            match deck::build(&root, name) {
                Ok(report) if json => Outcome::done(format!(
                    "{}\n",
                    json!({"deck": name, "message": report.message,
                        "changedSlides": report.changed, "dependentSlides": report.review,
                        "warnings": report.warnings})
                )),
                Ok(report) => Outcome::done(format!("{}\n", report.message)),
                Err(error) => Outcome::failed(1, &error),
            }
        }
        [] | ["help" | "--help" | "-h"] | ["deck", "--help" | "-h"] => {
            Outcome::done(format!("{USAGE}\n"))
        }
        _ => Outcome::failed(2, USAGE),
    }
}

/// `path` against the current directory, with `.` and `..` resolved by name.
fn absolute(path: &str) -> PathBuf {
    let joined = std::env::current_dir().unwrap_or_default().join(path);
    let mut resolved = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            other => resolved.push(other),
        }
    }
    resolved
}

/// The nearest ancestor (at most 30 levels) holding `.craft` or a Git entry; decks live in
/// `.craft/decks` of that project. Without one, the current directory.
fn project_root(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .take(30)
        .find(|directory| directory.join(".craft").is_dir() || directory.join(".git").exists())
        .unwrap_or(cwd)
        .to_path_buf()
}
