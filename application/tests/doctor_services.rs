//! `craft doctor` reads each configured code host or tracker with its CLI: fake CLIs stand in
//! for `gh`, named by absolute path in the binding, so each outcome has a stable code and a
//! fix, and `--offline` starts nothing.
mod support;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::{Homes, Repo, homes};

/// A fake CLI in `dir` that appends a line to `ran.log` beside it, then behaves as `kind`.
fn fake(dir: &Path, kind: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let log = dir.join("ran.log");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let body = match kind {
            "ok" => "echo '{\"name\":\"shop\"}'",
            "logged-out" => {
                "echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4"
            }
            "denied" => {
                "echo 'HTTP 403: Resource not accessible by integration (https://api.github.com/graphql)' >&2; exit 1"
            }
            _ => "sleep 30",
        };
        let path = dir.join(format!("gh-{kind}"));
        fs::write(
            &path,
            format!("#!/bin/sh\necho ran >> '{}'\n{body}\n", log.display()),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
    #[cfg(windows)]
    {
        let body = match kind {
            "ok" => "echo {\"name\":\"shop\"}",
            "logged-out" => {
                "echo To get started with GitHub CLI, please run:  gh auth login 1>&2\r\nexit /b 4"
            }
            "denied" => "echo HTTP 403: Resource not accessible by integration 1>&2\r\nexit /b 1",
            _ => "ping -n 30 127.0.0.1 >nul",
        };
        let path = dir.join(format!("gh-{kind}.cmd"));
        fs::write(
            &path,
            format!("@echo off\r\necho ran>>\"{}\"\r\n{body}\r\n", log.display()),
        )
        .unwrap();
        path
    }
}

fn bind(repo: &Repo, command: &Path) {
    let command = command.to_string_lossy();
    repo.write(
        ".craft/project.json",
        &json!({"formatVersion": 1, "services": {
            "codehost": {"setup": "github", "repository": "acme/shop", "command": command},
            "tasks": {"setup": "github", "repository": "acme/shop", "command": command},
        }})
        .to_string(),
    );
}

fn doctor(repo: &Repo, homes: &Homes, extra: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_craft"))
        .args(["doctor", "--root", repo.path(), "--json"])
        .args(extra)
        .env("CLAUDE_CONFIG_DIR", &homes.claude)
        .env_remove("CLAUDE_CODE_PLUGIN_CACHE_DIR")
        .env("CODEX_HOME", &homes.codex)
        .env("CRAFT_SERVICE_CHECK_TIMEOUT_MS", "500")
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
}

fn services(report: &Value) -> Vec<Value> {
    report["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["check"] == "services")
        .cloned()
        .collect()
}

fn runs(dir: &Path) -> usize {
    fs::read_to_string(dir.join("ran.log"))
        .map(|log| log.lines().count())
        .unwrap_or(0)
}

#[test]
fn doctor_reads_each_service_once_and_reports_stable_codes_with_fixes() {
    let repo = Repo::new("doctor-services", &[("README.md", "# shop\n")]);
    let homes = homes(&repo);
    let bin = PathBuf::from(repo.path()).with_extension("bin");
    let _ = fs::remove_dir_all(&bin);
    for (kind, code, fix) in [
        ("ok", "ok", None),
        ("logged-out", "not-logged-in", Some("gh auth login")),
        ("denied", "access-denied", Some("read access to acme/shop")),
        ("slow", "timeout", Some("network")),
    ] {
        let dir = bin.join(kind);
        bind(&repo, &fake(&dir, kind));
        let report = doctor(&repo, &homes, &[]);
        let rows = services(&report);
        assert_eq!(rows.len(), 2, "{report}");
        for row in &rows {
            assert_eq!(row["code"], code, "{kind}: {row}");
        }
        // Both services name the same read: it runs once.
        assert_eq!(runs(&dir), 1, "{kind}");
        let next = report["next"].to_string();
        match fix {
            Some(fix) => assert!(next.contains(fix), "{kind}: {next}"),
            None => assert!(!next.contains("codehost:"), "{next}"),
        }
        assert_eq!(report["blocking"], false);
    }

    bind(&repo, &bin.join("absent").join("gh"));
    let rows = services(&doctor(&repo, &homes, &[]));
    assert_eq!(rows[0]["code"], "command-missing", "{rows:?}");
}

#[test]
fn offline_and_mcp_bindings_start_nothing() {
    let repo = Repo::new("doctor-services-offline", &[("README.md", "# shop\n")]);
    let homes = homes(&repo);
    let dir = PathBuf::from(repo.path()).with_extension("bin");
    let _ = fs::remove_dir_all(&dir);
    bind(&repo, &fake(&dir, "ok"));
    let rows = services(&doctor(&repo, &homes, &["--offline"]));
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row["code"], "not-checked");
        assert_eq!(row["status"], "unknown");
    }
    assert_eq!(runs(&dir), 0, "--offline starts no process");

    repo.write(
        ".craft/project.json",
        &json!({"formatVersion": 1, "services": {
            "tasks": {"setup": "jira", "transport": "mcp", "site": "acme.atlassian.net"},
        }})
        .to_string(),
    );
    let rows = services(&doctor(&repo, &homes, &[]));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["code"], "not-checked");
    assert!(rows[0]["detail"].as_str().unwrap().contains("MCP"));
}
