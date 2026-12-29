//! `craft doctor` over fake Claude Code and Codex homes: a bundle whose runtime matches its
//! manifest reports ok; an altered or missing runtime in an enabled package exits 1; nothing
//! in the host homes is written.
mod support;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use support::{Repo, doctor, doctor_with, homes};

fn host<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["host"] == name)
        .unwrap()
}

/// Every file under `dir` with its bytes, to show nothing was written.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(tree(&path));
        } else {
            found.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
    found.sort();
    found
}

#[test]
fn doctor_reads_host_installs_and_blocks_only_on_a_runtime_that_cannot_run() {
    let repo = Repo::new("doctor", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    fs::create_dir_all(Path::new(repo.path()).join(".claude")).unwrap();
    fs::write(
        Path::new(repo.path()).join(".claude/settings.local.json"),
        json!({"enabledPlugins": {"craft-delivery@mp": true}}).to_string(),
    )
    .unwrap();
    let before = (tree(&homes.claude), tree(&homes.codex));

    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["blocking"], false);
    let claude = host(&report, "claude");
    assert_eq!(
        claude["packages"].as_array().unwrap().len(),
        1,
        "only this project's install: {claude}"
    );
    assert_eq!(
        claude["packages"][0]["checks"][1]["status"], "ok",
        "{claude}"
    );
    let codex = host(&report, "codex");
    assert_eq!(codex["checks"][0]["detail"], "project trusted");
    // One of the two declared hooks has a recorded approval.
    assert!(
        codex
            .to_string()
            .contains("1 of 2 hooks have no recorded approval"),
        "{codex}"
    );
    assert_eq!(host(&report, "cursor")["status"], "not-installed");
    assert_eq!(
        (tree(&homes.claude), tree(&homes.codex)),
        before,
        "doctor writes nothing"
    );
    // The secret-file rule is on by default; Claude's own deny rule is offered, not written.
    let secret = |report: &Value| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "secret-files")
            .map(|c| c["status"].clone())
    };
    assert_eq!(secret(&report), Some(json!("off")), "{report}");
    fs::write(
        Path::new(repo.path()).join(".claude/settings.json"),
        json!({"permissions": {"deny": ["Read(**/.env)"]}}).to_string(),
    )
    .unwrap();
    let (_, report) = doctor(&repo, &homes);
    assert_eq!(secret(&report), Some(json!("ok")), "{report}");
    fs::remove_file(Path::new(repo.path()).join(".claude/settings.json")).unwrap();
    // Codex's selected permission profile and Cursor's ignore list are read the same way.
    let named = |report: &Value, name: &str| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == name)
            .map(|c| c["status"].clone())
    };
    assert_eq!(named(&report, "secret-files-codex"), Some(json!("off")));
    assert_eq!(named(&report, "secret-files-cursor"), None, "no overlay");
    let config = homes.codex.join("config.toml");
    let before = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!(
            "default_permissions = \"edit\"\n{before}\n[permissions.edit.filesystem.\":workspace_roots\"]\n\".\" = \"write\"\n\"**/*.env\" = \"deny\"\n"
        ),
    )
    .unwrap();
    let cursor = Path::new(repo.path()).join(".cursor");
    fs::create_dir_all(&cursor).unwrap();
    fs::write(cursor.join("hooks.json"), r#"{"version":1,"hooks":{}}"#).unwrap();
    let (_, report) = doctor(&repo, &homes);
    assert_eq!(
        named(&report, "secret-files-codex"),
        Some(json!("ok")),
        "{report}"
    );
    assert_eq!(
        named(&report, "secret-files-cursor"),
        Some(json!("ok")),
        "{report}"
    );
    fs::write(
        Path::new(repo.path()).join(".cursorignore"),
        "dist/\n!.env\n",
    )
    .unwrap();
    let (_, report) = doctor(&repo, &homes);
    assert_eq!(
        named(&report, "secret-files-cursor"),
        Some(json!("off")),
        "{report}"
    );
    fs::write(&config, before).unwrap();
    fs::remove_dir_all(&cursor).unwrap();
    fs::remove_file(Path::new(repo.path()).join(".cursorignore")).unwrap();

    // An altered runtime in the enabled Claude package blocks, and still reports in full.
    let runtime = homes.claude.join(
        "plugins/cache/mp/craft-delivery/0.0.5/support/native-bin/test-target/native-bin/craft",
    );
    fs::write(&runtime, b"tampered").unwrap();
    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 1);
    assert_eq!(report["blocking"], true);
    assert!(
        host(&report, "claude")
            .to_string()
            .contains("does not match its manifest digest")
    );

    // The same package disabled: its runtime no longer matters.
    fs::write(
        Path::new(repo.path()).join(".claude/settings.local.json"),
        json!({"enabledPlugins": {"craft-delivery@mp": false}}).to_string(),
    )
    .unwrap();
    assert_eq!(doctor(&repo, &homes).0, 0);
}

/// The digests a build records for the package at `dir`.
fn record_files(dir: &Path) {
    let mut digests = serde_json::Map::new();
    for (path, bytes) in tree(dir) {
        let name = path.strip_prefix(dir).unwrap().to_string_lossy();
        let name = name.replace('\\', "/");
        if !name.starts_with("support/native-bin/") {
            digests.insert(name, json!(craft_engine::hash(&bytes)));
        }
    }
    let record = json!({"formatVersion": 1, "files": digests});
    fs::write(dir.join("support/files.json"), record.to_string()).unwrap();
}

/// A changed, a removed and an added file of an installed package are named without blocking,
/// and the project's own copy of the same skill is never compared.
#[test]
fn doctor_names_the_package_files_that_are_not_as_built() {
    let repo = Repo::new(
        "doctor-files",
        &[(".claude/skills/one/SKILL.md", "the project's own version\n")],
    );
    let homes = homes(&repo);
    fs::write(
        Path::new(repo.path()).join(".claude/settings.local.json"),
        json!({"enabledPlugins": {"craft-delivery@mp": true}}).to_string(),
    )
    .unwrap();
    let claude = homes.claude.join("plugins/cache/mp/craft-delivery/0.0.5");
    let codex = homes.codex.join("plugins/cache/pack/craft-delivery/0.0.5");
    let files = |name: &str| {
        let (code, report) = doctor(&repo, &homes);
        assert_eq!(code, 0, "{report}");
        host(&report, name)["packages"][0]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["check"] == "files")
            .unwrap()
            .clone()
    };
    assert_eq!(files("claude")["status"], "unknown", "nothing recorded");
    for package in [&claude, &codex] {
        fs::create_dir_all(package.join("skills/one/references")).unwrap();
        fs::write(package.join("skills/one/SKILL.md"), "one\n").unwrap();
        fs::write(package.join("skills/one/references/a.md"), "a\n").unwrap();
        record_files(package);
    }
    assert_eq!(files("claude")["status"], "ok");
    assert_eq!(files("codex")["status"], "ok");
    for package in [&claude, &codex] {
        fs::write(package.join("skills/one/SKILL.md"), "two\n").unwrap();
        fs::remove_file(package.join("platform-hooks/hooks.json")).unwrap();
        fs::write(package.join("skills/one/references/b.md"), "b\n").unwrap();
    }
    for name in ["claude", "codex"] {
        let found = files(name);
        assert_eq!(found["status"], "problem", "{found}");
        assert_eq!(found["changed"], json!(["skills/one/SKILL.md"]));
        assert_eq!(found["missing"], json!(["platform-hooks/hooks.json"]));
        assert_eq!(found["extra"], json!(["skills/one/references/b.md"]));
    }
}

/// Codex skips a hook whose approval was given to other plugin content, without a message:
/// doctor compares each approval with the installed plugin and says when to approve again.
#[test]
fn doctor_says_when_a_codex_update_left_its_hook_approvals_behind() {
    let repo = Repo::new("doctor-approvals", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    let plugin = homes.codex.join("plugins/cache/pack/craft-delivery/0.0.5");
    let content = craft_platform::host_install::codex_content_hash(&plugin).unwrap();
    let mut config = fs::read_to_string(homes.codex.join("config.toml")).unwrap();
    config.push_str(&format!("trusted_content_hash = \"{content}\"\n\n[hooks.state.\"craft-delivery@pack:platform-hooks/hooks.json:session_start:0:0\"]\ntrusted_hash = \"sha256:bb\"\ntrusted_content_hash = \"{content}\"\n"));
    fs::write(homes.codex.join("config.toml"), config).unwrap();
    let approval = |report: &Value| {
        host(report, "codex")["packages"][0]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "approval")
            .unwrap()
            .clone()
    };
    let (_, report) = doctor(&repo, &homes);
    let found = approval(&report);
    assert_eq!(found["status"], "ok", "{found}");
    assert!(
        found["detail"]
            .as_str()
            .unwrap()
            .contains("2 hook approvals recorded, given to the installed plugin content"),
        "{found}"
    );

    // An update changes a file of the plugin; its hook declarations stay the same.
    fs::write(plugin.join("support/craft"), "#!/bin/sh\n# 0.0.6\n").unwrap();
    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 0, "an approval to renew does not block: {report}");
    let found = approval(&report);
    assert_eq!(found["status"], "problem", "{found}");
    assert!(
        found["detail"]
            .as_str()
            .unwrap()
            .contains("2 of 2 hook approvals were given to other plugin content"),
        "{found}"
    );
    assert!(
        report["next"]
            .to_string()
            .contains("Trust craft-delivery@pack hooks again in Codex with `/hooks` in the terminal or Settings → Hooks"),
        "{report}"
    );
}

/// A Codex surface that never asks to trust hooks leaves them skipped without a word: doctor
/// counts the sessions since the last Craft hook that ran none, from Codex's own records.
#[test]
fn doctor_counts_codex_sessions_that_ran_no_craft_hook() {
    let repo = Repo::new("doctor-gap", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    let root = fs::canonicalize(repo.path()).unwrap();
    let sessions = |report: &Value| {
        host(report, "codex")["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "sessions")
            .cloned()
    };
    support::codex_session(&homes.codex, "S-old", &root, true);
    support::codex_started(&root, &homes.codex, "S-old");
    assert_eq!(sessions(&doctor(&repo, &homes).1), None);

    std::thread::sleep(std::time::Duration::from_millis(20));
    support::codex_session(&homes.codex, "S-skipped", &root, true);
    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 0, "skipped hooks do not block: {report}");
    let found = sessions(&report).expect("a sessions check");
    assert_eq!(found["status"], "problem", "{found}");
    let detail = found["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("1 Codex session in this project since")
            && detail
                .ends_with("ran no Craft hook: the safety policy checked none of their commands"),
        "{detail}"
    );
    assert!(
        report["next"].to_string().contains(
            "Trust Craft's hooks in Codex with `/hooks` in the terminal or Settings → Hooks"
        ),
        "{report}"
    );
}

/// Claude's status line is how Craft observes context usage: doctor offers the setup command
/// when none is set, accepts Craft's own on the installed package, and names a status line
/// left on an install that is gone. It writes no setting either way.
#[test]
fn doctor_offers_the_claude_status_line_and_finds_one_left_behind() {
    let repo = Repo::new("doctor-statusline", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    let settings = Path::new(repo.path()).join(".claude/settings.local.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let write = |status_line: Option<String>| {
        let mut value = json!({"enabledPlugins": {"craft-delivery@mp": true}});
        if let Some(command) = status_line {
            value["statusLine"] = json!({"type": "command", "command": command});
        }
        fs::write(&settings, value.to_string()).unwrap();
    };
    let check = |report: &Value| {
        host(report, "claude")["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "status-line")
            .cloned()
            .unwrap_or_else(|| panic!("{report}"))
    };
    let installed = homes.claude.join("plugins/cache/mp/craft-delivery/0.0.5");

    write(None);
    let before = fs::read(&settings).unwrap();
    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 0, "{report}");
    assert_eq!(check(&report)["status"], "off");
    let offer = report["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .find(|n| n.contains("host-setup --host claude --package craft-delivery"))
        .unwrap_or_else(|| panic!("{report}"));
    assert!(offer.contains("support/craft"), "{offer}");
    assert_eq!(
        fs::read(&settings).unwrap(),
        before,
        "doctor writes nothing"
    );

    write(Some(format!(
        "'{}' statusline claude --package 'craft-delivery' --native-stdin",
        installed.join("support/craft").display()
    )));
    let (_, report) = doctor(&repo, &homes);
    assert_eq!(check(&report)["status"], "ok", "{report}");

    write(Some(
        "'/gone/craft-delivery/0.0.4/support/craft' statusline claude --package 'craft-delivery' --native-stdin"
            .into(),
    ));
    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 0);
    assert_eq!(check(&report)["status"], "problem", "{report}");
    assert!(
        report.to_string().contains("which no longer exists"),
        "{report}"
    );
    // Craft's own line is repaired by setup; one a user changed is theirs to edit. Setup
    // writes no status line on Windows, so there even Craft's own is set by hand.
    let next = |report: &Value| report["next"].to_string();
    if cfg!(windows) {
        assert!(next(&report).contains("Set statusLine.command"), "{report}");
        assert!(!next(&report).contains("--apply"), "{report}");
    } else {
        assert!(
            next(&report).contains("host-setup --host claude --package craft-delivery")
                && next(&report).contains("--apply (points Craft's status line"),
            "{report}"
        );
    }
    write(Some(
        "'/gone/craft-delivery/0.0.4/support/craft' statusline claude --package 'craft-delivery' --native-stdin | cat"
            .into(),
    ));
    let (_, report) = doctor(&repo, &homes);
    assert_eq!(check(&report)["status"], "problem", "{report}");
    assert!(next(&report).contains("Set statusLine.command"), "{report}");

    // Set up before the stable launcher, at the installed version: fine now, and setup again
    // keeps it working after the next update.
    write(Some(format!(
        "'{}' statusline claude --package 'craft-delivery' --native-stdin",
        installed.join("support/craft").display()
    )));
    let (_, report) = doctor(&repo, &homes);
    assert_eq!(check(&report)["status"], "ok", "{report}");
    assert_eq!(
        next(&report).contains("keeps working after the next update"),
        !cfg!(windows),
        "{report}"
    );

    // A stable launcher is followed to the package it runs.
    let stable = Path::new(repo.path()).join("data/statusline");
    let through = |launcher: &Path| {
        craft_platform::host_launcher::point(&stable, launcher).unwrap();
        write(Some(format!(
            "'{}' statusline claude --package 'craft-delivery' --native-stdin",
            stable.display()
        )));
        doctor(&repo, &homes).1
    };
    let report = through(&installed.join("support/craft"));
    assert_eq!(check(&report)["status"], "ok", "{report}");
    assert!(!next(&report).contains("next update"), "{report}");
    let report = through(Path::new("/gone/craft-delivery/0.0.4/support/craft"));
    assert_eq!(check(&report)["status"], "problem", "{report}");
    assert!(
        check(&report)["detail"].as_str().unwrap().contains(
            "which runs /gone/craft-delivery/0.0.4/support/craft, which no longer exists"
        ),
        "{report}"
    );

    // Another copy of the installed version (a marketplace directory) is fine; an older is not.
    for (version, status) in [("0.0.5", "ok"), ("0.0.4", "problem")] {
        let copy = homes.claude.join(format!("marketplace-{version}"));
        support::installed_bundle(&copy, version);
        write(Some(format!(
            "'{}' statusline claude --package 'craft-delivery' --native-stdin",
            copy.join("support/craft").display()
        )));
        let (_, report) = doctor(&repo, &homes);
        assert_eq!(check(&report)["status"], status, "{report}");
    }

    write(Some("my-own-status-line".into()));
    let (_, report) = doctor(&repo, &homes);
    assert_eq!(check(&report)["status"], "off");
    assert!(
        !report.to_string().contains("host-setup --host claude"),
        "{report}"
    );
}

/// Claude's secret-file deny rules are written only with `--deny-secret-files`: into the
/// project's local settings, keeping every other key and rule, once.
#[test]
fn doctor_writes_claudes_secret_file_deny_rules_only_on_consent() {
    let repo = Repo::new("doctor-secret-deny", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    let settings = Path::new(repo.path()).join(".claude/settings.local.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let kept = json!({
        "enabledPlugins": {"craft-delivery@mp": true},
        "permissions": {"allow": ["Bash(npm test)"], "ask": ["Bash(git push:*)"], "deny": ["Bash(rm:*)"]}
    });
    fs::write(&settings, kept.to_string()).unwrap();
    let secret = |report: &Value| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == "secret-files")
            .map(|c| c["status"].clone())
    };
    let homes_before = (tree(&homes.claude), tree(&homes.codex));

    let before = fs::read(&settings).unwrap();
    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 0, "{report}");
    assert_eq!(secret(&report), Some(json!("off")), "{report}");
    assert!(
        report
            .to_string()
            .contains("craft doctor --deny-secret-files"),
        "{report}"
    );
    assert!(report.get("secretFilesWritten").is_none());
    assert_eq!(
        fs::read(&settings).unwrap(),
        before,
        "no consent, nothing written"
    );

    let (code, report) = doctor_with(&repo, &homes, &["--deny-secret-files"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(
        report["secretFilesWritten"]["status"], "written",
        "{report}"
    );
    assert_eq!(secret(&report), Some(json!("ok")), "{report}");
    let written: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(written["enabledPlugins"], kept["enabledPlugins"]);
    assert_eq!(
        written["permissions"]["allow"],
        kept["permissions"]["allow"]
    );
    assert_eq!(written["permissions"]["ask"], kept["permissions"]["ask"]);
    let deny = written["permissions"]["deny"].as_array().unwrap();
    assert_eq!(deny[0], "Bash(rm:*)");
    assert!(deny.contains(&json!("Read(**/.env)")), "{written}");
    assert_eq!(
        (tree(&homes.claude), tree(&homes.codex)),
        homes_before,
        "user settings untouched"
    );

    let after = fs::read(&settings).unwrap();
    let (_, report) = doctor_with(&repo, &homes, &["--deny-secret-files"]);
    assert_eq!(report["secretFilesWritten"]["status"], "already-configured");
    assert_eq!(fs::read(&settings).unwrap(), after);
}

/// A hook that answered nothing because its input was too large to read is counted, so a
/// silent hook is not taken for one with nothing to say.
#[test]
fn doctor_counts_hook_runs_that_gave_no_answer() {
    use std::io::Write;
    let repo = Repo::new("doctor-unanswered", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    let (_, report) = doctor(&repo, &homes);
    assert!(!report.to_string().contains("gave no answer"), "{report}");

    let large = format!(
        r#"{{"tool_name":"Read","cwd":{},"session_id":"S-1","tool_response":"{}"}}"#,
        json!(repo.path()),
        "x".repeat(1024 * 1024 + 1)
    );
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
        .args([
            "hook",
            "claude",
            "after-tool",
            "--package",
            "craft-delivery",
        ])
        .args(["--handler", "deliver", "--scope", "any"])
        .current_dir(repo.path())
        .env("CRAFT_EVIDENCE_WARM", "0")
        .env_remove("CRAFT_PACKAGE_ROOT")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(large.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    // Silent to the host: an advisory hook never turns unread input into an error.
    assert_eq!(
        (output.status.code(), output.stdout.as_slice()),
        (Some(0), &b""[..]),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let (_, report) = doctor(&repo, &homes);
    let claude = host(&report, "claude");
    let found = claude["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "answers")
        .unwrap_or_else(|| panic!("{claude}"));
    assert_eq!(found["status"], "problem");
    let detail = found["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("1 hook run gave no answer since ")
            && detail.contains(": 1 with input not read")
            && detail.contains("; last after-tool at "),
        "{detail}"
    );
    assert_eq!(report["blocking"], false);
}

/// Each host can leave hook evidence while its custom home is invisible to the other.
#[test]
fn doctor_distinguishes_cross_host_visibility_and_starts_with_the_invoking_host() {
    for (current, hidden, marker, setting) in [
        ("codex", "claude", "CODEX_THREAD_ID", "CLAUDE_CONFIG_DIR"),
        ("claude", "codex", "CLAUDECODE", "CODEX_HOME"),
    ] {
        let repo = Repo::new("doctor-cross-host", &[("README.md", "x\n")]);
        let homes = homes(&repo);
        assert!(craft_platform::telemetry::append(
            Path::new(repo.path()),
            &[json!({
                "schemaVersion": 1, "name": "host.hook", "host": hidden, "timestamp": "2026-11-18T09:00:00Z",
                "packVersion": "0.0.5", "outcome": "success",
                "attributes": {"package": "craft-delivery", "lifecycle": "session-start"}
            })]
        ));
        let command = || {
            let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_craft"));
            command
                .args(["doctor", "--root", repo.path()])
                .env("CLAUDE_CONFIG_DIR", &homes.claude)
                .env("CODEX_HOME", &homes.codex)
                .env_remove("CLAUDE_CODE_PLUGIN_CACHE_DIR")
                .env_remove("CLAUDECODE")
                .env_remove("CODEX_THREAD_ID")
                .env(marker, "fixture")
                .env(setting, Path::new(repo.path()).join("unseen-home"));
            command
        };
        let output = command().arg("--json").output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["currentHost"], current);
        assert_eq!(report["hosts"][0]["host"], current);
        assert_eq!(host(&report, hidden)["status"], "install-not-visible");
        assert_eq!(host(&report, hidden)["configurationVariable"], setting);
        assert_eq!(host(&report, "cursor")["status"], "not-installed");
        assert_eq!(report["blocking"], false);
        let output = command().output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.lines().nth(1).unwrap().starts_with(current), "{text}");
        let line = text.lines().find(|line| line.starts_with(hidden)).unwrap();
        assert!(
            line.contains("install not visible from this environment") && line.contains(setting),
            "{text}"
        );
        assert!(!line.contains("not installed"));
        // An explicit identity overrides inherited markers; ambiguous or absent markers
        // must not turn historical hook activity into a claim about this invocation.
        let output = command()
            .args(["--host", hidden, "--json"])
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["hosts"][0]["host"], hidden);
        for both in [false, true] {
            let mut cmd = command();
            cmd.env_remove("CLAUDECODE").env_remove("CODEX_THREAD_ID");
            if both {
                cmd.env("CLAUDECODE", "1").env("CODEX_THREAD_ID", "fixture");
            }
            let output = cmd.arg("--json").output().unwrap();
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert!(report["currentHost"].is_null());
            assert_eq!(report["hosts"][0]["host"], "claude");
        }
    }
}

#[test]
fn doctor_lists_the_hosts_own_command_rules_beside_crafts_outcome() {
    let repo = Repo::new("doctor-host-rules", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    fs::create_dir_all(Path::new(repo.path()).join(".claude")).unwrap();
    fs::write(
        Path::new(repo.path()).join(".claude/settings.local.json"),
        json!({"enabledPlugins": {"craft-delivery@mp": true}, "permissions": {
            "deny": ["Bash(git push --force:*)", "Read(./.env)"],
            "allow": ["Bash(gh pr create *)", "Bash(npm test)"],
        }})
        .to_string(),
    )
    .unwrap();
    fs::create_dir_all(homes.codex.join("rules")).unwrap();
    fs::write(
        homes.codex.join("rules/default.rules"),
        "prefix_rule(pattern = [\"npm\", \"publish\"], decision = \"forbidden\")\n",
    )
    .unwrap();
    let before = tree(&homes.codex);

    let (code, report) = doctor(&repo, &homes);
    assert_eq!(code, 0, "{report}");
    let named = |name: &str| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("{name}: {report}"))
    };
    let claude = named("host-rules");
    assert_eq!(claude["status"], "ok", "{claude}");
    let detail = claude["detail"].as_str().unwrap();
    assert!(
        detail.contains("forbid `git push --force:*` (local): Craft: ask (force-push)"),
        "{detail}"
    );
    assert!(
        detail.contains("allow `gh pr create *` (local): Craft: ask (post-to-code-host)"),
        "an allow Craft still stops is named: {detail}"
    );
    assert!(detail.contains("2 allow rules, 1 of them"), "{detail}");
    let codex = named("host-rules-codex");
    assert_eq!(codex["status"], "ok", "{codex}");
    assert!(
        codex["detail"]
            .as_str()
            .unwrap()
            .contains("forbid `npm publish` (user default.rules): Craft: ask (publish-release)"),
        "{codex}"
    );
    assert_eq!(tree(&homes.codex), before, "doctor writes nothing");
}

/// Claude Code keeps `installedAt` from the first install when it updates a plugin and records
/// the update as `lastUpdated`: the installed version came in then.
#[test]
fn doctor_dates_a_claude_install_by_its_last_update() {
    let repo = Repo::new("doctor-updated", &[("README.md", "x\n")]);
    let homes = homes(&repo);
    let record = homes.claude.join("plugins/installed_plugins.json");
    let mut installed: Value = serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
    installed["plugins"]["craft-delivery@mp"][0]["lastUpdated"] = json!("2026-12-06T09:14:30.979Z");
    fs::write(&record, installed.to_string()).unwrap();
    fs::create_dir_all(Path::new(repo.path()).join(".claude")).unwrap();
    fs::write(
        Path::new(repo.path()).join(".claude/settings.local.json"),
        json!({"enabledPlugins": {"craft-delivery@mp": true}}).to_string(),
    )
    .unwrap();
    let (_, report) = doctor(&repo, &homes);
    let checks = host(&report, "claude")["packages"][0]["checks"].to_string();
    assert!(
        checks.contains("installed 0.0.5 at 2026-12-06T09:14:30.979Z"),
        "{checks}"
    );
}

/// A project that asks for a fail-closed safety hook is told so until `--fail-closed` writes it:
/// into Claude's local settings, with the installed launcher and `onFailure: "block"`, while
/// the Codex hook is printed, not written, and the Codex home stays as it was.
#[test]
fn fail_closed_is_reported_then_written_for_claude_and_printed_for_codex() {
    let repo = Repo::new(
        "doctor-fail-closed",
        &[(
            ".craft/project.json",
            r#"{"formatVersion":1,"safety":{"hookFailure":"closed"}}"#,
        )],
    );
    let homes = homes(&repo);
    let local = Path::new(repo.path()).join(".claude/settings.local.json");
    fs::create_dir_all(local.parent().unwrap()).unwrap();
    fs::write(
        &local,
        json!({"enabledPlugins": {"craft-delivery@mp": true}}).to_string(),
    )
    .unwrap();
    // A launcher from a release before fail-closed hooks would let the call through: nothing
    // is written for it.
    let launcher = homes
        .claude
        .join("plugins/cache/mp/craft-delivery/0.0.5/support/craft");
    let (_, report) = doctor_with(&repo, &homes, &["--fail-closed"]);
    let claude = report["failClosedWritten"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["host"] == "claude")
        .cloned()
        .unwrap();
    assert_eq!(claude["status"], "not-written", "{claude}");
    let untouched: Value = serde_json::from_str(&fs::read_to_string(&local).unwrap()).unwrap();
    assert!(untouched.get("hooks").is_none());
    // A release that fails closed before a tool call only: no hook its runtime does not know.
    fs::write(&launcher, "#!/bin/sh\n# CRAFT_HOOK_FAILURE\n").unwrap();
    let (_, report) = doctor_with(&repo, &homes, &["--fail-closed"]);
    let earlier: Value = serde_json::from_str(&fs::read_to_string(&local).unwrap()).unwrap();
    assert!(earlier["hooks"]["PreToolUse"].is_array(), "{earlier}");
    assert!(
        earlier["hooks"].get("PreSkillShellCommand").is_none(),
        "{earlier}"
    );
    let partly = report["configuration"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "hook-failure-claude")
        .unwrap();
    assert_eq!(partly["status"], "problem", "{partly}");
    assert!(
        partly["detail"]
            .as_str()
            .unwrap()
            .contains("while it loads")
    );
    fs::write(&local, untouched.to_string()).unwrap();
    for home in [&homes.claude, &homes.codex] {
        let bundle = if home == &homes.claude {
            launcher.clone()
        } else {
            home.join("plugins/cache/pack/craft-delivery/0.0.5/support/craft")
        };
        fs::write(
            bundle,
            "#!/bin/sh\n# CRAFT_HOOK_FAILURE before-skill-command\n",
        )
        .unwrap();
    }
    let codex_before = tree(&homes.codex);
    let named = |report: &Value, name: &str| {
        report["configuration"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["check"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("no {name}: {report}"))
    };

    let (_, report) = doctor(&repo, &homes);
    assert_eq!(named(&report, "hook-failure-claude")["status"], "problem");
    assert!(
        report["next"]
            .to_string()
            .contains("craft doctor --fail-closed")
    );
    let untouched: Value = serde_json::from_str(&fs::read_to_string(&local).unwrap()).unwrap();
    assert!(
        untouched.get("hooks").is_none(),
        "doctor writes nothing unasked"
    );

    let (_, report) = doctor_with(&repo, &homes, &["--fail-closed"]);
    let settings: Value = serde_json::from_str(&fs::read_to_string(&local).unwrap()).unwrap();
    let hook = &settings["hooks"]["PreToolUse"][0]["hooks"][0];
    assert_eq!(hook["onFailure"], "block", "{settings}");
    let command = hook["command"].as_str().unwrap();
    assert!(
        command.starts_with("CRAFT_HOOK_FAILURE=closed '"),
        "{command}"
    );
    // Windows paths mix separators; the launcher is the same file either way.
    assert!(
        command.replace('\\', "/").contains("craft-delivery/0.0.5/support/craft' hook claude before-tool --package craft-delivery --handler observe"),
        "{command}"
    );
    let skill = &settings["hooks"]["PreSkillShellCommand"][0];
    assert_eq!(skill["matcher"], "Bash|PowerShell");
    assert_eq!(skill["hooks"][0]["onFailure"], "block");
    assert_eq!(
        skill["hooks"][0]["command"],
        command.replace(" before-tool ", " before-skill-command ")
    );
    assert_eq!(settings["enabledPlugins"]["craft-delivery@mp"], true);
    assert_eq!(
        named(&report, "hook-failure-claude")["status"],
        "ok",
        "{report}"
    );
    let written = report["failClosedWritten"].as_array().unwrap();
    let codex = written.iter().find(|w| w["host"] == "codex").unwrap();
    assert_eq!(codex["status"], "printed");
    let printed = &codex["entry"]["hooks"]["PreToolUse"][0]["hooks"][0];
    assert_eq!(printed["onFailure"], "block");
    assert!(
        printed["commandWindows"]
            .as_str()
            .unwrap()
            .starts_with("$env:CRAFT_HOOK_FAILURE='closed'; & '"),
        "{printed}"
    );
    assert_eq!(
        tree(&homes.codex),
        codex_before,
        "the Codex home is not written"
    );
    assert!(!Path::new(repo.path()).join(".codex/hooks.json").exists());

    // The install the hook names is gone, as after an upgrade: every tool call would stop.
    fs::remove_dir_all(homes.claude.join("plugins/cache/mp/craft-delivery/0.0.5")).unwrap();
    let (_, report) = doctor(&repo, &homes);
    let gone = named(&report, "hook-failure-claude");
    assert_eq!(gone["status"], "problem", "{gone}");
    assert!(gone["detail"].as_str().unwrap().contains("is gone"));
}

/// Run Craft's delivery hook for Claude Code at `lifecycle` with `payload`, as the host does.
fn claude_hook(repo: &Repo, lifecycle: &str, payload: &Value) {
    use std::io::Write;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
        .args(["hook", "claude", lifecycle, "--package", "craft-delivery"])
        .args(["--handler", "deliver", "--scope", "any"])
        .current_dir(repo.path())
        .env("CRAFT_EVIDENCE_WARM", "0")
        .env_remove("CRAFT_PACKAGE_ROOT")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn doctor_says_whether_a_compactions_resume_reached_the_model() {
    let repo = Repo::new("doctor-resume", &[("value.mjs", "export const v = 1;\n")]);
    let homes = homes(&repo);
    let resume = |report: &Value, name: &str| {
        host(report, name)["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["check"] == "resume")
            .cloned()
    };
    repo.cli(&[
        "task-start",
        "--session",
        "S-1",
        "--task",
        "fix",
        "--goal",
        "Fix it",
        "--file",
        "value.mjs",
    ])
    .unwrap();
    let payload = |event: &str| {
        json!({"hook_event_name": event, "session_id": "S-1", "cwd": repo.path(),
            "source": "compact", "trigger": "auto"})
    };
    claude_hook(&repo, "before-compact", &payload("PreCompact"));
    let (_, report) = doctor(&repo, &homes);
    let waiting = resume(&report, "claude").unwrap_or_else(|| panic!("{report}"));
    assert_eq!(waiting["status"], "unknown", "{waiting}");
    assert!(
        waiting["detail"]
            .as_str()
            .unwrap()
            .contains("1 not delivered yet (it goes with the next SessionStart (compact)"),
        "{waiting}"
    );

    claude_hook(&repo, "after-compact", &payload("SessionStart"));
    let (_, report) = doctor(&repo, &homes);
    let found = resume(&report, "claude").unwrap_or_else(|| panic!("{report}"));
    assert_eq!(found["status"], "ok", "{found}");
    let detail = found["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("after compaction in 1 session: 1 delivered; last delivered by SessionStart (compact) at "),
        "{detail}"
    );
    assert_eq!(report["blocking"], false);
}
