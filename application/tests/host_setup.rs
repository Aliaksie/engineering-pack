//! CLI-to-settings and native-observation-to-session acceptance checks.
use craft_application::{cli, statusline};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "craft-host-setup-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join("bundle/support")).unwrap();
        fs::write(path.join("bundle/support/craft"), "launcher").unwrap();
        fs::create_dir_all(path.join("project")).unwrap();
        Self(path)
    }
    fn root(&self) -> PathBuf {
        self.0.join("project")
    }
    /// Where Craft keeps the status line's stable launcher in this fixture.
    fn data_home(&self) -> PathBuf {
        self.0.join("data")
    }
    #[cfg(not(windows))]
    fn launcher(&self) -> PathBuf {
        self.data_home()
            .join("craft/launchers/claude/craft-engineering/statusline")
    }
    #[cfg(not(windows))]
    fn settings(&self) -> PathBuf {
        self.root().join(".claude/settings.local.json")
    }
    fn run(&self, command: &str, args: &[&str]) -> craft_application::Outcome {
        let mut argv = vec![
            command.into(),
            "--root".into(),
            self.root().to_str().unwrap().into(),
            "--bundle".into(),
            self.0.join("bundle").to_str().unwrap().into(),
        ];
        if command == "statusline" {
            // This entry point takes the host before its options.
            argv[0] = args[0].into();
            argv.extend(args[1..].iter().map(|s| s.to_string()));
            return statusline::run(&argv, &mut std::io::empty(), false);
        }
        argv.extend(args.iter().map(|s| s.to_string()));
        if command == "host-setup" {
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
                .args(&argv)
                .env("CLAUDE_CONFIG_DIR", self.0.join("user-settings"))
                .env("XDG_DATA_HOME", self.data_home())
                .output()
                .unwrap();
            return craft_application::Outcome {
                exit_code: output.status.code().unwrap_or(1),
                stdout: String::from_utf8(output.stdout).unwrap(),
                stderr: String::from_utf8(output.stderr).unwrap(),
                export: None,
            };
        }
        cli::run(&argv)
    }
    fn json(&self, command: &str, args: &[&str]) -> Value {
        let result = self.run(command, args);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        serde_json::from_str(&result.stdout).unwrap()
    }
    fn data(&self, name: &str, value: &Value) -> PathBuf {
        let file = self.0.join(name);
        fs::write(&file, value.to_string()).unwrap();
        file
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn at(delta: i64) -> String {
    craft_engine::timestamp::format(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
            + delta,
    )
}
#[test]
#[cfg(not(windows))]
fn preview_apply_and_conflicts_preserve_consumer_configuration() {
    let f = Fixture::new();
    let args = ["--host", "claude", "--package", "craft-engineering"];
    let preview = f.json("host-setup", &args);
    assert!(
        !f.root().join(".claude").exists(),
        "preview must not configure the host"
    );
    assert_eq!(preview["permissions"]["applied"], false);
    fs::create_dir(f.root().join(".claude")).unwrap();
    let settings = f.root().join(".claude/settings.local.json");
    let existing = json!({"permissions":{"deny":["Bash(secret *)"]},"env":{"CUSTOM":"value"}});
    fs::write(&settings, existing.to_string()).unwrap();
    let applied = f.json(
        "host-setup",
        &[
            "--host",
            "claude",
            "--package",
            "craft-engineering",
            "--apply",
        ],
    );
    assert_eq!(
        applied["display"]["application"]["status"],
        "configured-unverified"
    );
    let actual: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(actual["permissions"], existing["permissions"]);
    assert_eq!(actual["env"], existing["env"]);
    assert_eq!(
        actual["statusLine"],
        preview["display"]["merge"]["statusLine"]
    );
    assert!(
        !actual["statusLine"]["command"]
            .as_str()
            .unwrap()
            .contains("--root"),
        "native worktree chooses storage"
    );
    assert_eq!(
        f.json(
            "host-setup",
            &[
                "--host",
                "claude",
                "--package",
                "craft-engineering",
                "--apply"
            ]
        )["display"]["application"]["status"],
        "already-configured"
    );
    fs::write(
        &settings,
        r#"{"statusLine":{"type":"command","command":"custom"},"keep":true}"#,
    )
    .unwrap();
    let before = fs::read(&settings).unwrap();
    assert_ne!(
        f.run(
            "host-setup",
            &[
                "--host",
                "claude",
                "--package",
                "craft-engineering",
                "--apply"
            ]
        )
        .exit_code,
        0
    );
    assert_eq!(fs::read(&settings).unwrap(), before);
}
#[cfg(not(windows))]
const APPLY: [&str; 5] = [
    "--host",
    "claude",
    "--package",
    "craft-engineering",
    "--apply",
];

/// The status line `host-setup` wrote before it used a stable launcher.
#[cfg(not(windows))]
fn direct(launcher: &str, package: &str) -> Value {
    json!({"type": "command",
        "command": format!("'{launcher}' statusline claude --package '{package}' --native-stdin")})
}

/// A Claude hook of the package at `bundle`, as its hook command runs it.
#[cfg(unix)]
fn hook(f: &Fixture, bundle: &std::path::Path, lifecycle: &str) {
    use std::io::Write;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
        .args(["hook", "claude", lifecycle])
        .args(["--package", "craft-engineering", "--handler", "deliver"])
        .env("CRAFT_PACKAGE_ROOT", bundle)
        .env("CRAFT_EVIDENCE_WARM", "0")
        .env("CLAUDE_CONFIG_DIR", f.0.join("user-settings"))
        .env("XDG_DATA_HOME", f.data_home())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let payload = json!({"session_id": "S-1", "cwd": f.root(), "source": "startup",
        "prompt": "go on"});
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// An update removes the package folder the status line ran. The setting names a stable
/// launcher instead, and the next session start of the installed package points it there:
/// the configured command keeps producing output with no edit of the settings.
#[test]
#[cfg(unix)]
fn the_status_line_keeps_working_after_an_update_removes_its_package() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let applied = f.json("host-setup", &APPLY);
    assert_eq!(
        applied["display"]["application"]["status"],
        "configured-unverified"
    );
    let settings = fs::read(f.settings()).unwrap();
    let configured: Value = serde_json::from_slice(&settings).unwrap();
    let command = configured["statusLine"]["command"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        command,
        format!(
            "'{}' statusline claude --package 'craft-engineering' --native-stdin",
            f.launcher().display()
        )
    );
    let old = fs::canonicalize(f.0.join("bundle/support/craft")).unwrap();
    assert!(
        fs::read_to_string(f.launcher())
            .unwrap()
            .contains(&format!("exec '{}' \"$@\"", old.display()))
    );
    let launcher = fs::read(f.launcher()).unwrap();

    // Setting it up twice changes nothing.
    assert_eq!(
        f.json("host-setup", &APPLY)["display"]["application"]["status"],
        "already-configured"
    );
    assert_eq!(fs::read(f.settings()).unwrap(), settings);
    assert_eq!(fs::read(f.launcher()).unwrap(), launcher);

    // The update: a new package folder, the old one removed. A session start of the
    // package elsewhere leaves a launcher that still runs alone.
    let new = f.0.join("bundle-new");
    fs::create_dir_all(new.join("support")).unwrap();
    let script = new.join("support/craft");
    fs::write(&script, "#!/bin/sh\nprintf 'new %s|' \"$*\"; cat\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    hook(&f, &new, "session-start");
    assert_eq!(fs::read(f.launcher()).unwrap(), launcher);
    fs::remove_dir_all(f.0.join("bundle")).unwrap();
    hook(&f, &new, "session-start");
    assert_eq!(fs::read(f.settings()).unwrap(), settings);
    assert!(
        fs::read_to_string(f.launcher())
            .unwrap()
            .contains("bundle-new")
    );

    // A session the update moved to the new package follows at its next prompt.
    fs::write(f.launcher(), &launcher).unwrap();
    hook(&f, &new, "before-prompt");
    assert!(
        fs::read_to_string(f.launcher())
            .unwrap()
            .contains("bundle-new")
    );

    let output = std::process::Command::new("sh")
        .args(["-c", &command])
        .stdin(std::fs::File::open(f.data("payload.json", &json!({"session_id": "S-1"}))).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        r#"new statusline claude --package craft-engineering --native-stdin|{"session_id":"S-1"}"#
    );
}

/// Setup replaces Craft's own status line whose launcher an update removed, or that serves
/// the same package; a custom command that runs Craft among other things stays as it is.
#[test]
#[cfg(not(windows))]
fn setup_replaces_its_own_stale_status_line_and_keeps_a_custom_one() {
    let f = Fixture::new();
    fs::create_dir_all(f.settings().parent().unwrap()).unwrap();
    let gone = "/gone/craft-engineering/0.0.10/support/craft";
    let custom = |display: Value| {
        fs::write(f.settings(), json!({"statusLine": display}).to_string()).unwrap();
        let before = fs::read(f.settings()).unwrap();
        let refused = f.run("host-setup", &APPLY);
        assert_ne!(refused.exit_code, 0, "{display}");
        assert!(
            refused.stderr.contains("merge the preview manually"),
            "{}",
            refused.stderr
        );
        assert_eq!(fs::read(f.settings()).unwrap(), before);
        assert!(
            !f.data_home().exists(),
            "a refused setup writes no launcher"
        );
    };
    let mut piped = direct(gone, "craft-engineering");
    piped["command"] = json!(format!("{} | cat", piped["command"].as_str().unwrap()));
    custom(piped);
    let mut padded = direct(gone, "craft-engineering");
    padded["padding"] = json!(0);
    custom(padded);
    let live = fs::canonicalize(f.0.join("bundle/support/craft")).unwrap();
    custom(direct(live.to_str().unwrap(), "craft-delivery"));

    let preview = f.json("host-setup", &APPLY[..4]);
    for stale in [
        direct(gone, "craft-engineering"),
        direct(gone, "craft-delivery"),
        direct(live.to_str().unwrap(), "craft-engineering"),
    ] {
        fs::write(
            f.settings(),
            json!({"statusLine": stale, "keep": true}).to_string(),
        )
        .unwrap();
        let applied = f.json("host-setup", &APPLY);
        let application = &applied["display"]["application"];
        assert_eq!(application["status"], "configured-unverified", "{applied}");
        assert_eq!(application["replaced"]["statusLine"], stale);
        let actual: Value = serde_json::from_slice(&fs::read(f.settings()).unwrap()).unwrap();
        assert_eq!(
            actual,
            json!({"statusLine": preview["display"]["merge"]["statusLine"], "keep": true})
        );
    }
}

#[test]
#[cfg(not(windows))]
fn inherited_displays_are_reported_and_preserved_with_native_precedence() {
    let f = Fixture::new();
    let user = f.0.join("user-settings/settings.json");
    let shared = f.root().join(".claude/settings.json");
    let local = f.root().join(".claude/settings.local.json");
    fs::create_dir_all(user.parent().unwrap()).unwrap();
    fs::create_dir_all(shared.parent().unwrap()).unwrap();
    let args = ["--host", "claude", "--package", "craft-engineering"];
    let apply = [
        "--host",
        "claude",
        "--package",
        "craft-engineering",
        "--apply",
    ];
    for (path, command) in [(&user, "user-display"), (&shared, "shared-display")] {
        let contents =
            json!({"statusLine":{"type":"command","command":command},"keep":true}).to_string();
        fs::write(path, &contents).unwrap();
        let preview = f.json("host-setup", &args);
        assert_eq!(
            preview["display"]["current"]["statusLine"]["command"],
            command
        );
        assert_eq!(
            fs::canonicalize(preview["display"]["current"]["source"].as_str().unwrap()).unwrap(),
            fs::canonicalize(path).unwrap()
        );
        assert_ne!(f.run("host-setup", &apply).exit_code, 0);
        assert!(!local.exists());
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
    }
    // An effective Craft display is idempotent even with custom inherited values.
    let preview = f.json("host-setup", &args);
    fs::write(&local, preview["display"]["merge"].to_string()).unwrap();
    let before = fs::read(&local).unwrap();
    assert_eq!(
        f.json("host-setup", &apply)["display"]["application"]["status"],
        "already-configured"
    );
    assert_eq!(fs::read(&local).unwrap(), before);
    // An inherited Craft display needs no higher-precedence local override either.
    fs::remove_file(&local).unwrap();
    fs::write(&shared, preview["display"]["merge"].to_string()).unwrap();
    assert_eq!(
        f.json("host-setup", &apply)["display"]["application"]["status"],
        "already-configured"
    );
    assert!(!local.exists());
}

#[test]
fn permission_suggestions_are_scoped_and_never_applied() {
    let f = Fixture::new();
    for host in [
        "claude",
        "codex",
        "cursor",
        "copilot",
        "gemini",
        "gemini-extension",
        "jetbrains",
        "agents",
    ] {
        let preview = f.json(
            "host-setup",
            &["--host", host, "--package", "craft-engineering"],
        );
        assert_eq!(preview["connection"], "unverified");
        assert_eq!(preview["compaction"]["control"], "not-connected");
        let permissions = f.json("permissions", &["--host", host]);
        let commands = permissions["commands"].as_array().unwrap();
        for excluded in [
            "host-setup",
            "checkpoint-save",
            "checkpoint-read",
            "operation",
            "project-evidence",
            "plan-integrate",
            "task-step",
        ] {
            assert!(!commands.contains(&json!(excluded)));
        }
        assert_eq!(permissions["applied"], false);
        assert_ne!(
            f.run("permissions", &["--host", host, "--apply"]).exit_code,
            0
        );
        if host != "claude" {
            assert_ne!(
                f.run(
                    "host-setup",
                    &["--host", host, "--package", "craft-engineering", "--apply"]
                )
                .exit_code,
                0
            );
        }
    }
    assert!(!f.root().join(".claude").exists());
    assert!(!f.root().join(".codex").exists());
}
#[test]
fn forwarded_native_events_feed_session_and_compaction_invalidates_usage() {
    let f = Fixture::new();
    let event = json!({"method":"thread/tokenUsage/updated","params":{"threadId":"s1","turnId":"t1","tokenUsage":{
        "last":{"inputTokens":100,"cachedInputTokens":80},"total":{"inputTokens":1000,"outputTokens":200,"totalTokens":1200},"modelContextWindow":1000}}});
    let data = f.data("native.json", &event);
    let time = at(-3000);
    f.json(
        "host-observe",
        &[
            "--host",
            "codex",
            "--session",
            "s1",
            "--data",
            data.to_str().unwrap(),
            "--observed-at",
            &time,
        ],
    );
    let status = f.json("session", &["--session", "s1", "--json"]);
    assert_eq!(status["usage"]["currentTokens"], 100);
    let declared = f.data("session.json", &json!({"sessionId":"s1"}));
    let from_json = f.json("session", &["--data", declared.to_str().unwrap(), "--json"]);
    assert_eq!(from_json["usage"], status["usage"]);
    assert_eq!(from_json["hostContext"], status["hostContext"]);
    let display = f.json(
        "statusline",
        &[
            "codex",
            "--package",
            "craft-engineering",
            "--data",
            declared.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(display["usage"], status["usage"]);
    assert_eq!(display["hostContext"], status["hostContext"]);
    assert_ne!(
        f.run(
            "session",
            &[
                "--session",
                "different",
                "--data",
                declared.to_str().unwrap(),
                "--json"
            ]
        )
        .exit_code,
        0
    );
    assert_eq!(status["usage"]["usedRatio"], 0.1);
    assert_eq!(status["host"]["reliableCompaction"], true);
    let text = f.run("session", &["--session", "s1"]);
    assert_eq!(text.exit_code, 0, "{}", text.stderr);
    assert!(
        text.stdout
            .contains("Consumed: 1000 input + 200 output = 1200 tokens")
    );

    assert_eq!(status["hostContext"]["consumption"]["totalTokens"], 1200);
    assert_eq!(
        f.json("session", &["--session", "different", "--json"])["usage"]["status"],
        "unknown"
    );
    assert_ne!(
        f.run(
            "host-observe",
            &[
                "--host",
                "codex",
                "--session",
                "different",
                "--data",
                data.to_str().unwrap(),
                "--observed-at",
                &time
            ]
        )
        .exit_code,
        0
    );
    assert_ne!(
        f.run(
            "host-observe",
            &[
                "--host",
                "codex",
                "--session",
                "s1",
                "--data",
                data.to_str().unwrap(),
                "--observed-at",
                &at(-180000)
            ]
        )
        .exit_code,
        0
    );
    assert_ne!(
        f.run(
            "host-observe",
            &[
                "--host",
                "codex",
                "--session",
                "s1",
                "--data",
                data.to_str().unwrap(),
                "--observed-at",
                &at(60000)
            ]
        )
        .exit_code,
        0
    );
    for (method, expected, delta) in [
        ("item/started", "started", -2000),
        ("item/completed", "completed", -1000),
    ] {
        let data=f.data("compact.json",&json!({"method":method,"params":{"threadId":"s1","turnId":"t1","item":{"type":"contextCompaction","id":"c1"}}}));
        f.json(
            "host-observe",
            &[
                "--host",
                "codex",
                "--session",
                "s1",
                "--data",
                data.to_str().unwrap(),
                "--observed-at",
                &at(delta),
            ],
        );
        let status = f.json("session", &["--session", "s1", "--json"]);
        assert_eq!(status["usage"]["status"], "unknown");
        assert_eq!(status["hostContext"]["compaction"]["status"], expected);
    }
}
#[test]
fn claude_live_payload_uses_its_worktree_and_persists_for_session_reads() {
    let f = Fixture::new();
    let cwd = f.root();
    let payload = json!({"cwd":cwd,"session_id":"s1","context_window":{"context_window_size":1000,"current_usage":{
        "input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":70}}});
    let args = vec![
        "claude".into(),
        "--package".into(),
        "craft-engineering".into(),
        "--bundle".into(),
        f.0.join("bundle").to_str().unwrap().into(),
        "--native-stdin".into(),
    ];
    let result = statusline::run(&args, &mut payload.to_string().as_bytes(), false);
    assert_eq!(result.exit_code, 0, "{}", result.stderr);
    assert!(result.stdout.contains("Context 100/1000 tokens"));
    let status = f.json("session", &["--session", "s1", "--json"]);
    assert_eq!(status["usage"]["currentTokens"], 100);
    assert!(cwd.join(".craft/state/sessions").exists());
    let missing = json!({"cwd":cwd,"session_id":"s1","context_window":{"context_window_size":1000,"current_usage":null}});
    let result = statusline::run(&args, &mut missing.to_string().as_bytes(), false);
    assert_eq!(result.exit_code, 0, "{}", result.stderr);
    assert_eq!(result.stdout, "Context usage unknown\n");
    assert_eq!(
        f.json("session", &["--session", "s1", "--json"])["usage"]["status"],
        "unknown"
    );
}
#[cfg(unix)]
#[test]
fn settings_symlinks_and_rule_metacharacters_are_not_followed_or_broadened() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let outside = f.0.join("outside");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, f.root().join(".claude")).unwrap();
    assert_ne!(
        f.run(
            "host-setup",
            &[
                "--host",
                "claude",
                "--package",
                "craft-engineering",
                "--apply"
            ]
        )
        .exit_code,
        0
    );
    assert!(!outside.join("settings.local.json").exists());
    fs::remove_file(f.root().join(".claude")).unwrap();
    fs::create_dir(f.root().join(".claude")).unwrap();
    let victim = f.data("victim.json", &json!({"keep":true}));
    symlink(&victim, f.root().join(".claude/settings.local.json")).unwrap();
    assert_ne!(
        f.run(
            "host-setup",
            &[
                "--host",
                "claude",
                "--package",
                "craft-engineering",
                "--apply"
            ]
        )
        .exit_code,
        0
    );
    assert_eq!(fs::read_to_string(&victim).unwrap(), "{\"keep\":true}");
    let wildcard = f.0.join("bundle[*]");
    fs::rename(f.0.join("bundle"), &wildcard).unwrap();
    let argv = [
        "permissions",
        "--host",
        "claude",
        "--root",
        f.root().to_str().unwrap(),
        "--bundle",
        wildcard.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let result = cli::run(&argv);
    assert_eq!(result.exit_code, 0, "{}", result.stderr);
    let output: Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(output["status"], "unsupported");
    assert!(output.get("merge").is_none());
}
