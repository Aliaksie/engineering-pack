//! Configuration layers as a team meets them: one organization file and one user file shared
//! by two repositories, on each deep host. A repository with no configuration of its own
//! inherits the baseline in its hooks and commands; the other overrides only what differs,
//! and `craft config` names the layer that won and the one it hid. A layer file that cannot
//! be used is an error naming the file, never a silent fallback.
mod support;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use support::Repo;

/// Git stands in for the organization's own tools: every test host has it.
const ORGANIZATION: &str = r#"{"formatVersion": 1,
  "routing": {"debtMarkers": true, "sessionSummary": false},
  "standards": [
    {"id": "commits", "anchor": "conventional-commits"},
    {"id": "review", "checklist": ["Tests cover the change"]},
    {"id": "licenses", "run": {"command": "git", "args": ["--version"]}},
    {"id": "audit", "run": {"command": "git", "args": ["--version"], "stage": "ci"}}],
  "safety": {"enabled": true, "deny": [
    {"id": "infra-destroy", "command": ["terraform", "destroy"], "reason": "tearing down shared infrastructure"}]}
}"#;
const USER: &str =
    r#"{"routing": {"sessionSummary": true}, "efficiency": {"review": {"mode": "manual"}}}"#;
/// The one repository that differs: its own review checklist, no license check, markers off.
const PROJECT: &str = r#"{"formatVersion": 1,
  "routing": {"debtMarkers": false},
  "standards": [
    {"id": "review", "checklist": ["Tests and a changelog line"]},
    {"id": "licenses", "disabled": true},
    {"id": "legacy", "disabled": true}]
}"#;

/// The machine both repositories live on: the organization file and a home directory
/// holding the user's file.
struct Machine {
    dir: PathBuf,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = path;
}

impl Machine {
    fn new(name: &str, organization: &str, user: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!("craft-layers-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let settings = dir.join("home/.config/craft");
        fs::create_dir_all(&settings).unwrap();
        fs::create_dir_all(dir.join("managed")).unwrap();
        let machine = Self { dir };
        fs::write(machine.organization(), organization).unwrap();
        if let Some(user) = user {
            fs::write(settings.join("preferences.json"), user).unwrap();
            private(&settings.join("preferences.json"));
        }
        private(&settings);
        private(&machine.dir.join("managed"));
        private(&machine.organization());
        machine
    }

    fn organization(&self) -> PathBuf {
        self.dir.join("managed/organization.json")
    }

    /// `craft <args>` on this machine with `input` on stdin.
    fn craft(&self, args: &[&str], input: &str) -> Output {
        let home = self.dir.join("home");
        let mut child = Command::new(env!("CARGO_BIN_EXE_craft"))
            .args(args)
            .env("CRAFT_ORGANIZATION_CONFIG", self.organization())
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("CRAFT_EVIDENCE_WARM", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// The JSON result of a command that succeeds.
    fn json(&self, repo: &Repo, args: &[&str]) -> Value {
        let mut argv = vec![args[0], "--root", repo.path(), "--json"];
        argv.extend(&args[1..]);
        let output = self.craft(&argv, "");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {stderr}");
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{args:?}: {stderr}"))
    }

    /// What the host is told by a hook: `deny <reason>` for a refused tool call, else the
    /// context the hook adds.
    fn hook(&self, host: &str, repo: &Repo, lifecycle: &str, extra: Value) -> String {
        let mut payload = json!({"session_id": format!("S-{host}"), "cwd": repo.path()});
        for (key, value) in extra.as_object().unwrap() {
            payload[key] = value.clone();
        }
        let args = [
            "hook",
            host,
            lifecycle,
            "--package",
            "craft-delivery",
            "--handler",
            "deliver",
        ];
        let output = self.craft(&args, &payload.to_string());
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        match output.status.code() {
            Some(2) => format!("deny {stderr}"),
            Some(0) if stdout.contains(r#""deny""#) => format!("deny {stdout}"),
            Some(0) => {
                let wire: Value = serde_json::from_str(&stdout).unwrap_or(Value::Null);
                wire["hookSpecificOutput"]["additionalContext"]
                    .as_str()
                    .map_or(stdout, str::to_string)
            }
            code => panic!("{lifecycle} exit {code:?}: {stderr}"),
        }
    }
}

fn shell(host: &str, command: &str, output: &str) -> Value {
    let response = match host {
        "codex" => json!(output),
        _ => json!({"stdout": output, "stderr": ""}),
    };
    json!({"hook_event_name": "PostToolUse", "tool_name": "Bash",
        "tool_input": {"command": command}, "tool_response": response})
}

fn row<'a>(report: &'a Value, list: &str, field: &str) -> &'a Value {
    report[list]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["field"] == field)
        .unwrap_or_else(|| panic!("{field} in {report}"))
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap_or_else(|| panic!("list: {list}"))
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect()
}

fn layer<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|layer| layer["name"] == name)
        .unwrap()
}

fn shared_baseline(host: &str) {
    let machine = Machine::new(host, ORGANIZATION, Some(USER));
    let files = [("src/a.txt", "a\n")];
    let inherits = Repo::new(&format!("layers-inherit-{host}"), &files);
    let differs = Repo::new(
        &format!("layers-differ-{host}"),
        &[(".craft/project.json", PROJECT), ("src/a.txt", "a\n")],
    );

    // A repository with no configuration of its own has the whole baseline.
    let config = machine.json(&inherits, &["config", "--explain"]);
    assert_eq!(
        config["order"],
        json!([
            "bundled",
            "detected",
            "organization",
            "team",
            "user",
            "project"
        ])
    );
    assert_eq!(layer(&config, "organization")["state"], "loaded");
    assert_eq!(layer(&config, "user")["state"], "loaded");
    assert_eq!(layer(&config, "project")["state"], "absent");
    assert_eq!(
        row(&config, "values", "standards[commits]")["origin"],
        "organization"
    );
    assert_eq!(
        row(&config, "values", "routing.debtMarkers")["origin"],
        "organization"
    );
    // The user's own switch wins over the organization's and says what it hid.
    let summary = row(&config, "overrides", "routing.sessionSummary");
    assert_eq!(
        (&summary["origin"], &summary["value"]),
        (&json!("user"), &json!(true))
    );
    assert_eq!(
        summary["overrides"][0],
        json!({"origin": "organization", "value": false})
    );
    let settings = machine.json(&inherits, &["settings"]);
    assert_eq!(
        ids(&settings["settings"]["standards"]),
        ["commits", "review", "licenses", "audit"]
    );
    assert_eq!(settings["origins"]["efficiency.review.mode"], "user");
    assert_eq!(settings["safety"]["origin"], "organization");
    assert_eq!(layer(&settings, "organization")["state"], "loaded");
    assert_eq!(layer(&settings, "user")["state"], "loaded");

    // The other repository overrides only what differs; each override names the layer it hid,
    // and the one that changes nothing is said.
    let config = machine.json(&differs, &["config"]);
    assert_eq!(layer(&config, "project")["state"], "loaded");
    let markers = row(&config, "overrides", "routing.debtMarkers");
    assert_eq!(
        (&markers["origin"], &markers["value"]),
        (&json!("project"), &json!(false))
    );
    assert_eq!(markers["overrides"][0]["origin"], "organization");
    let review = row(&config, "overrides", "standards[review]");
    assert_eq!(
        review["value"]["checklist"][0],
        "Tests and a changelog line"
    );
    assert_eq!(
        review["overrides"][0]["value"]["checklist"][0],
        "Tests cover the change"
    );
    let licenses = row(&config, "overrides", "standards[licenses]");
    assert_eq!(licenses["disabled"], true);
    assert_eq!(licenses["overrides"][0]["origin"], "organization");
    assert_eq!(
        row(&config, "overrides", "standards[legacy]")["disablesNothing"],
        true
    );
    let settings = machine.json(&differs, &["settings"]);
    assert_eq!(
        ids(&settings["settings"]["standards"]),
        ["commits", "review", "audit"]
    );
    assert_eq!(
        settings["entries"]["standards"],
        json!({"commits": "organization", "review": "project", "audit": "organization"})
    );
    // A route names the layer of each standard the project does not declare itself.
    let route = machine.json(
        &differs,
        &["route", "--intent", "implement", "--file", "src/a.txt"],
    );
    let layers: Vec<(&str, Option<&str>)> = route["standards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["id"].as_str().unwrap(), s["layer"].as_str()))
        .collect();
    assert!(
        layers.contains(&("commits", Some("organization"))),
        "{layers:?}"
    );
    assert!(layers.contains(&("review", None)), "{layers:?}");
    let only = machine.json(&differs, &["config", "--explain", "--field", "safety"]);
    assert!(
        only["values"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["field"].as_str().unwrap().starts_with("safety")),
        "{only}"
    );

    // The organization's check runs by `craft check` at its stage where it is inherited, and
    // is not run where the project turned it off; the CI check is left to CI in both.
    let checked = machine.json(&inherits, &["check", "--file", "src/a.txt"]);
    assert_eq!(checked["result"], "passed", "{checked}");
    assert_eq!(ids(&checked["checks"]), ["licenses"]);
    assert_eq!(ids(&checked["left"]), ["audit"]);
    let checked = machine.json(&differs, &["check", "--file", "src/a.txt"]);
    assert!(ids(&checked["checks"]).is_empty(), "{checked}");
    assert_eq!(ids(&checked["left"]), ["audit"]);

    // The hooks of both repositories act on the same baseline.
    for repo in [&inherits, &differs] {
        machine.hook(host, repo, "session-start", json!({"source": "startup"}));
        let refused = machine.hook(
            host,
            repo,
            "before-tool",
            json!({"hook_event_name": "PreToolUse", "tool_name": "Bash",
                "tool_input": {"command": "terraform destroy -auto-approve"}}),
        );
        assert!(refused.starts_with("deny "), "{refused}");
        assert!(
            refused.contains("rule `infra-destroy`: tearing down shared infrastructure"),
            "{refused}"
        );
        repo.write("src/a.txt", "b\n");
        repo.git(&["commit", "-qam", "Changed a"]);
        let committed = machine.hook(
            host,
            repo,
            "after-tool",
            shell(
                host,
                "git commit -am 'Changed a'",
                "[main 1a2b3c] Changed a",
            ),
        );
        assert!(committed.contains("conventional-commits"), "{committed}");
    }
}

#[test]
fn claude_code_shares_one_baseline_across_two_repositories() {
    shared_baseline("claude");
}

#[test]
fn codex_shares_one_baseline_across_two_repositories() {
    shared_baseline("codex");
}

#[test]
fn a_layer_that_cannot_be_used_is_an_error_naming_its_file() {
    let repo = Repo::new("layers-broken", &[("src/a.txt", "a\n")]);
    let failure = |machine: &Machine, args: &[&str]| {
        let mut argv = vec![args[0], "--root", repo.path()];
        argv.extend(&args[1..]);
        let output = machine.craft(&argv, "");
        assert!(!output.status.success(), "{args:?} succeeded");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let named = |machine: &Machine, error: &str, reason: &str| {
        let file = machine.organization();
        assert!(
            error.contains(&format!("organization layer {}", file.display()))
                && error.contains(reason),
            "{error}"
        );
    };
    let truncated = Machine::new("truncated", r#"{"routing": "#, None);
    for command in ["config", "settings", "check"] {
        named(
            &truncated,
            &failure(&truncated, &[command]),
            "EOF while parsing",
        );
    }
    // A hook says so and lets the host continue: no partial configuration is applied quietly.
    let said = truncated.hook(
        "claude",
        &repo,
        "session-start",
        json!({"source": "startup"}),
    );
    assert!(said.contains("unavailable: organization layer"), "{said}");
    // The review package's shell guard cannot evaluate its policy and refuses the command.
    let payload = json!({"session_id": "S-guard", "cwd": repo.path(),
        "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "ls"}});
    let guard = [
        "hook",
        "claude",
        "before-tool",
        "--package",
        "craft-review",
        "--handler",
        "review-read-only",
        "--scope",
        "shell",
    ];
    let output = truncated.craft(&guard, &payload.to_string());
    // Fails closed as a permission decision, not as a failed hook.
    let refused = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{refused}");
    assert!(
        refused.contains(r#""permissionDecision":"deny""#),
        "{refused}"
    );
    assert!(
        refused.contains("Policy could not be evaluated: organization layer"),
        "{refused}"
    );
    let project_only = Machine::new("project-only", r#"{"modules": []}"#, None);
    let error = failure(&project_only, &["config"]);
    named(&project_only, &error, "unknown layer field: modules");
    let user = Machine::new(
        "user",
        "{}",
        Some(r#"{"standards": [{"id": "a", "file": "a.md"}]}"#),
    );
    let error = failure(&user, &["config"]);
    assert!(
        error.contains("user layer ")
            && error.contains("preferences.json")
            && error.contains("file names a project file"),
        "{error}"
    );
    // A project file that cannot be used is named the same way.
    repo.write(
        ".craft/project.json",
        r#"{"formatVersion": 1, "routing": {"other": true}}"#,
    );
    let fine = Machine::new("fine", "{}", None);
    let error = failure(&fine, &["config"]);
    assert!(
        error.contains("project.json: ") && error.contains("unknown routing field"),
        "{error}"
    );
}

/// One organization or user file is read by every installed build, and builds differ in
/// version: a switch a newer build added is left out and named, never a reason to stop.
#[test]
fn a_field_this_build_does_not_know_in_a_shared_layer_is_ignored_and_named() {
    let repo = Repo::new("layers-skew", &[("src/a.txt", "a\n")]);
    let machine = Machine::new(
        "skew",
        r#"{"routing": {"debtMarkers": true}, "futureSection": {"on": true}}"#,
        Some(r#"{"routing": {"futureSwitch": true, "stopReview": false}}"#),
    );
    let report = machine.json(&repo, &["config"]);
    assert_eq!(
        layer(&report, "organization")["ignored"],
        json!(["futureSection"])
    );
    assert_eq!(
        layer(&report, "user")["ignored"],
        json!(["routing.futureSwitch"])
    );
    assert_eq!(layer(&report, "user")["values"], 1);
    let output = machine.craft(&["config", "--root", repo.path()], "");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("    ignored, not known to this build: routing.futureSwitch"),
        "{text}"
    );
    // The fields the build knows still apply, and hooks work.
    let settings = machine.json(&repo, &["settings"]);
    assert_eq!(settings["settings"]["routing"]["debtMarkers"], true);
    assert_eq!(settings["settings"]["routing"]["stopReview"], false);
    assert!(
        settings["settings"]["routing"]
            .get("futureSwitch")
            .is_none()
    );
    let said = machine.hook(
        "claude",
        &repo,
        "session-start",
        json!({"source": "startup"}),
    );
    assert!(!said.contains("unavailable"), "{said}");
    // Doctor names them where a user looks when Craft seems off.
    let output = machine.craft(&["doctor", "--root", repo.path(), "--json"], "");
    let doctor: Value = serde_json::from_slice(&output.stdout).unwrap();
    let noted = doctor["configuration"].to_string();
    assert!(
        noted.contains("routing.futureSwitch not known to craft")
            && noted.contains("futureSection not known to craft"),
        "{noted}"
    );
    // The project's own file is read by the build that works on it: still an error there.
    repo.write(
        ".craft/project.json",
        r#"{"formatVersion": 1, "routing": {"futureSwitch": true}}"#,
    );
    let output = machine.craft(&["config", "--root", repo.path()], "");
    assert!(!output.status.success());
}

#[cfg(unix)]
#[test]
fn an_organization_file_others_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new("layers-writable", &[("src/a.txt", "a\n")]);
    let machine = Machine::new("writable", ORGANIZATION, None);
    fs::set_permissions(machine.organization(), fs::Permissions::from_mode(0o666)).unwrap();
    let output = machine.craft(&["config", "--root", repo.path()], "");
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("not writable by others"), "{error}");
}

#[test]
fn without_layer_files_a_project_is_configured_alone() {
    let repo = Repo::new(
        "layers-none",
        &[(".craft/project.json", PROJECT), ("src/a.txt", "a\n")],
    );
    let machine = Machine::new("none", "{}", None);
    fs::remove_file(machine.organization()).unwrap();
    let config = machine.json(&repo, &["config"]);
    assert_eq!(layer(&config, "organization")["state"], "absent");
    assert_eq!(layer(&config, "user")["state"], "absent");
    // Entries that would remove a baseline standard are reported, not errors: the same
    // project file works on a machine without the baseline.
    let fields: Vec<&str> = config["overrides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["standards[licenses]", "standards[legacy]"]);
    let settings = machine.json(&repo, &["settings"]);
    assert_eq!(ids(&settings["settings"]["standards"]), ["review"]);
    assert!(settings.get("entries").is_none(), "{settings}");
}

/// CI and a teammate without the organization file: the project commits a copy of it with
/// `craft config --sync --apply`, and that copy is the organization layer wherever the machine
/// has none. Where the machine has one, the copy is only compared with it.
#[test]
fn a_committed_copy_of_the_organization_file_reaches_a_machine_without_one() {
    let machine = Machine::new("pin", ORGANIZATION, None);
    let repo = Repo::new("layers-pin", &[("src/a.txt", "a\n")]);
    let pin = Path::new(repo.path())
        .join(".craft")
        .join("organization.json");

    let preview = machine.json(&repo, &["config", "--sync"]);
    assert_eq!(preview["sync"]["state"], "absent");
    assert_eq!(preview["sync"]["applied"], false);
    assert!(!pin.exists(), "a preview writes nothing");
    let written = machine.json(&repo, &["config", "--sync", "--apply"]);
    assert_eq!(written["sync"]["applied"], true);
    let again = machine.json(&repo, &["config", "--sync", "--apply"]);
    assert_eq!(
        (&again["sync"]["state"], &again["sync"]["applied"]),
        (&json!("matches"), &json!(false))
    );
    let config = machine.json(&repo, &["config"]);
    let organization = layer(&config, "organization");
    assert_eq!(organization["state"], "loaded");
    assert_eq!(organization["pin"]["state"], "matches");

    // The runner has no organization file: the copy is the layer, with its checks and rules.
    fs::remove_file(machine.organization()).unwrap();
    let config = machine.json(&repo, &["config", "--explain"]);
    let organization = layer(&config, "organization");
    assert_eq!(organization["state"], "pinned");
    let settings = machine.json(&repo, &["settings"]);
    assert_eq!(layer(&settings, "organization")["state"], "pinned");
    assert_eq!(organization["file"], pin.to_string_lossy().as_ref());
    assert_eq!(
        row(&config, "values", "standards[commits]")["origin"],
        "organization"
    );
    let checked = machine.json(&repo, &["check", "--file", "src/a.txt", "--stage", "ci"]);
    assert_eq!(checked["result"], "passed", "{checked}");
    assert_eq!(ids(&checked["checks"]), ["licenses", "audit"]);
    machine.hook(
        "claude",
        &repo,
        "session-start",
        json!({"source": "startup"}),
    );
    let refused = machine.hook(
        "claude",
        &repo,
        "before-tool",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Bash",
            "tool_input": {"command": "terraform destroy -auto-approve"}}),
    );
    assert!(refused.contains("rule `infra-destroy`"), "{refused}");
    let output = machine.craft(&["config", "--root", repo.path(), "--sync"], "");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("no organization file on this machine"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // The administrator changes the file: the machine's own wins and the copy is said to differ.
    let changed = ORGANIZATION.replace("Tests cover the change", "Tests and docs cover it");
    fs::write(machine.organization(), &changed).unwrap();
    private(&machine.organization());
    let config = machine.json(&repo, &["config", "--explain"]);
    assert_eq!(layer(&config, "organization")["pin"]["state"], "differs");
    assert_eq!(
        row(&config, "values", "standards[review]")["value"]["checklist"][0],
        "Tests and docs cover it"
    );
    let text = machine.craft(&["config", "--root", repo.path()], "");
    assert!(
        String::from_utf8_lossy(&text.stdout).contains("differs"),
        "{}",
        String::from_utf8_lossy(&text.stdout)
    );
    let synced = machine.json(&repo, &["config", "--sync", "--apply"]);
    assert_eq!(synced["sync"]["state"], "differs");
    assert_eq!(synced["sync"]["applied"], true);
    let config = machine.json(&repo, &["config"]);
    assert_eq!(layer(&config, "organization")["pin"]["state"], "matches");

    // A copy that cannot be used is an error naming it, like any layer file.
    fs::remove_file(machine.organization()).unwrap();
    fs::write(&pin, r#"{"formatVersion": 1, "modules": []}"#).unwrap();
    let output = machine.craft(&["config", "--root", repo.path()], "");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("organization layer (pinned)"), "{stderr}");
}

#[test]
fn each_layer_adds_secret_file_patterns_and_config_explain_names_the_layer() {
    let organization = r#"{"formatVersion": 1, "safety": {"secretFiles": [
        {"id": "vault-files", "pattern": "*.vault"},
        {"id": "legacy-keys", "pattern": "*.keys"}]}}"#;
    let user = r#"{"safety": {"secretFiles": [{"id": "acme-token", "pattern": ".acme/token"}]}}"#;
    let project = r#"{"formatVersion": 1, "safety": {"secretFiles": [
        {"id": "legacy-keys", "disabled": true},
        {"id": "signing", "pattern": "config/keys/*"}]}}"#;
    let machine = Machine::new("secret-files", organization, Some(user));
    let repo = Repo::new(
        "layers-secret-files",
        &[
            (".craft/project.json", project),
            ("conf/prod.vault", "TOKEN=real\n"),
            ("old.keys", "k\n"),
        ],
    );
    let config = machine.json(&repo, &["config", "--explain"]);
    for (field, origin) in [
        ("safety.secretFiles[vault-files]", "organization"),
        ("safety.secretFiles[acme-token]", "user"),
        ("safety.secretFiles[signing]", "project"),
    ] {
        assert_eq!(row(&config, "values", field)["origin"], origin, "{field}");
    }
    let removed = row(&config, "overrides", "safety.secretFiles[legacy-keys]");
    assert_eq!(
        (&removed["origin"], &removed["disabled"]),
        (&json!("project"), &json!(true))
    );
    assert_eq!(removed["overrides"][0]["origin"], "organization");
    let text = machine.craft(&["config", "--root", repo.path(), "--explain"], "");
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains(r#"safety.secretFiles[vault-files] = {"id":"vault-files","pattern":"*.vault"} (organization)"#),
        "{text}"
    );
    let settings = machine.json(&repo, &["settings"]);
    assert_eq!(
        settings["safety"]["secretFiles"],
        json!([
            {"id": "vault-files", "pattern": "*.vault", "source": "organization"},
            {"id": "acme-token", "pattern": ".acme/token", "source": "user"},
            {"id": "signing", "pattern": "config/keys/*", "source": "project"},
        ])
    );
    // The hooks judge reads against every layer's patterns.
    let read = |host: &str, command: &str| {
        machine.hook(
            host,
            &repo,
            "before-tool",
            json!({"hook_event_name": "PreToolUse", "tool_name": "Bash",
                "tool_input": {"command": command}}),
        )
    };
    let refused = read("codex", "cat conf/prod.vault");
    assert!(refused.starts_with("deny "), "{refused}");
    assert!(refused.contains("read-secret-file"), "{refused}");
    assert!(read("codex", "cat ~/.acme/token").starts_with("deny "));
    assert!(!read("codex", "cat old.keys").starts_with("deny"));
    let asked = machine.hook(
        "claude",
        &repo,
        "before-tool",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Read",
            "tool_input": {"file_path": "conf/prod.vault"}}),
    );
    assert!(asked.contains(r#""ask""#), "{asked}");
}

#[test]
fn an_unusable_layer_leaves_project_intelligence_running_with_the_project_patterns() {
    let machine = Machine::new(
        "secret-files-broken",
        r#"{"formatVersion": 1, "safety": {"enabled": "x"}}"#,
        None,
    );
    let project = r#"{"formatVersion": 1, "safety": {"secretFiles": [
        {"id": "prod", "pattern": "prod-*.json"}]}}"#;
    let repo = Repo::new(
        "layers-secret-files-broken",
        &[
            (".craft/project.json", project),
            ("config/prod-eu.json", "{\"needle\": 1}\n"),
            ("config/dev-eu.json", "{\"needle\": 2}\n"),
        ],
    );
    let request = |operation: &str, input: Value| {
        let request = json!({"formatVersion": 1, "operation": operation, "input": input});
        let output = machine.craft(&[], &request.to_string());
        let response: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
        assert_eq!(response["ok"], true, "{operation}: {response}");
        response["result"].clone()
    };
    let refreshed = request("refresh", json!({"root": repo.path()}));
    assert_eq!(refreshed["coverage"]["sources"], 1, "{refreshed}");
    let located = request(
        "locate",
        json!({"root": repo.path(), "request": {"terms": ["needle"], "paths": ["config"]}}),
    );
    let paths: Vec<&str> = located["matches"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|found| found["path"].as_str())
        .collect();
    assert_eq!(paths, ["config/dev-eu.json"], "{located}");
    assert_eq!(located["skipped"]["secret"], 1, "{located}");
}

/// A repository can commit any entry under `.craft/`, including a symbolic link where the pin
/// used to be staged or at the pin itself. Writing the pin never writes through either link
/// to a file outside the project: a link at the staging name is left alone, and a linked pin
/// is refused as before.
#[cfg(unix)]
#[test]
fn writing_the_pin_never_follows_a_link_the_repository_committed() {
    let machine = Machine::new("pin-links", ORGANIZATION, None);
    let repo = Repo::new("layers-pin-links", &[("src/a.txt", "a\n")]);
    let craft = Path::new(repo.path()).join(".craft");
    fs::create_dir_all(&craft).unwrap();
    let outside = machine.dir.join("outside.txt");
    fs::write(&outside, "outside\n").unwrap();
    let staged = craft.join(".organization.json.craft");
    std::os::unix::fs::symlink(&outside, &staged).unwrap();

    let written = machine.json(&repo, &["config", "--sync", "--apply"]);
    assert_eq!(written["sync"]["applied"], true, "{written}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
    assert!(
        fs::symlink_metadata(&staged)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let pin = craft.join("organization.json");
    assert!(fs::symlink_metadata(&pin).unwrap().file_type().is_file());
    let pinned: Value = serde_json::from_str(&fs::read_to_string(&pin).unwrap()).unwrap();
    assert_eq!(pinned, serde_json::from_str::<Value>(ORGANIZATION).unwrap());

    fs::remove_file(&pin).unwrap();
    std::os::unix::fs::symlink(&outside, &pin).unwrap();
    let output = machine.craft(&["config", "--root", repo.path(), "--sync", "--apply"], "");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("may not be a symlink"), "{stderr}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
}

fn skill_file(name: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {name} for the team\n---\n{body}\n")
}

fn skill_row<'a>(route: &'a Value, id: &str) -> &'a Value {
    route["explanation"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["skill"] == id)
        .unwrap_or_else(|| panic!("no {id} in {route:#}"))
}

#[test]
fn a_route_explains_where_each_rule_and_skill_came_from() {
    let machine = Machine::new("explain", ORGANIZATION, Some(USER));
    let declared = r#"{"formatVersion": 1,
      "standards": [{"id": "licenses", "disabled": true}],
      "skills": {
        "declared": [{"name": "team-review", "path": ".claude/skills/team-review",
                      "replaces": ["craft-review:review-change"]}],
        "disables": ["craft-engineering:testing-engineering"]}}"#;
    let team = skill_file("team-review", "Our review.");
    let edited = skill_file("review-change", "A locally edited copy.");
    let repo = Repo::new(
        "layers-explain",
        &[
            (".craft/project.json", declared),
            (".claude/skills/team-review/SKILL.md", &team),
            (".claude/skills/review-change/SKILL.md", &edited),
            ("src/a.txt", "a\n"),
        ],
    );
    // The same skill installed for the user, which Claude Code runs over the project's.
    let user = machine.dir.join("home/.claude/skills/team-review");
    fs::create_dir_all(&user).unwrap();
    fs::write(user.join("SKILL.md"), skill_file("team-review", "My own.")).unwrap();
    let bundle = support::bundle();
    let args = [
        "route",
        "--prompt",
        "review the billing change",
        "--file",
        "src/a.txt",
        "--host",
        "claude",
        "--explain",
        "--bundle",
        &bundle,
    ];
    let route = machine.json(&repo, &args);
    assert_eq!(route["intent"], "review");
    let standards = route["explanation"]["standards"].as_array().unwrap();
    let standard = |id: &str| standards.iter().find(|row| row["id"] == id).unwrap();
    assert_eq!(standard("commits")["layer"], "organization");
    assert_eq!(
        standard("licenses"),
        &json!({"id": "licenses", "status": "disabled", "layer": "project",
                "overrides": [{"origin": "organization"}]})
    );
    let safety = route["explanation"]["safety"].as_array().unwrap();
    assert!(
        safety
            .iter()
            .any(|row| row["field"] == "safety.deny[infra-destroy]"
                && row["layer"] == "organization"),
        "{safety:?}"
    );

    let displaced = skill_row(&route, "craft-review:review-change");
    assert_eq!(displaced["status"], "replaced");
    assert_eq!(displaced["replacedBy"], "project:team-review");
    assert_eq!(
        displaced["copies"],
        json!([{"path": ".claude/skills/review-change", "scope": "project",
                "name": "review-change", "content": "differs-from-installed-package"}])
    );
    let own = skill_row(&route, "project:team-review");
    assert_eq!(own["status"], "routed");
    let scopes: Vec<&str> = own["copies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|copy| copy["scope"].as_str().unwrap())
        .collect();
    assert_eq!(scopes, ["project", "user"]);
    assert_eq!(own["host"]["sameName"]["rule"], "user-wins");
    let disabled = skill_row(&route, "craft-engineering:testing-engineering");
    assert_eq!(
        (&disabled["status"], &disabled["layer"]),
        (&json!("disabled"), &json!("project"))
    );

    // The same answer as text for a person.
    let mut argv = vec!["route", "--root", repo.path()];
    argv.extend(&args[1..]);
    let output = machine.craft(&argv, "");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        text.contains("craft-review:review-change: replaced by project:team-review"),
        "{text}"
    );
    assert!(
        text.contains("host: claude runs the user copy ~/.claude/skills/team-review"),
        "{text}"
    );

    // Removing the declaration routes the package skill again; the project's copy stays a
    // second skill beside the plugin's.
    repo.write(".craft/project.json", r#"{"formatVersion": 1}"#);
    let route = machine.json(&repo, &args);
    let restored = skill_row(&route, "craft-review:review-change");
    assert_eq!(restored["status"], "routed");
    assert!(
        restored["upgrade"]
            .as_str()
            .unwrap()
            .contains("listed beside it"),
        "{restored}"
    );
}

#[test]
fn a_route_takes_an_intent_or_a_prompt_and_explain_only_where_it_applies() {
    let machine = Machine::new("explain-options", ORGANIZATION, None);
    let repo = Repo::new("layers-explain-options", &[("src/a.txt", "a\n")]);
    let refused = |args: &[&str], said: &str| {
        let mut argv = vec![args[0], "--root", repo.path()];
        argv.extend(&args[1..]);
        let output = machine.craft(&argv, "");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(said), "{args:?}: {stderr}");
    };
    refused(
        &["route", "--intent", "review", "--prompt", "review it"],
        "not both",
    );
    refused(
        &["route", "--prompt", "thanks"],
        "asks for nothing Craft routes",
    );
    refused(
        &["lookup", "--explain"],
        "--explain is supported by config and route",
    );
    refused(
        &["config", "--prompt", "review it"],
        "--prompt is supported by route",
    );
}
