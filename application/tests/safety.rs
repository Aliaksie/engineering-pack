//! The project's safety policy at the host boundary: a destructive shell command is refused
//! in each host's own format before it runs, other commands pass with no permission
//! decision. The policy is on until a project or a baseline layer turns it off.
mod support;
use serde_json::{Value, json};
use support::Repo;

const ON: &str = r#"{"formatVersion":1,"safety":{"enabled":true,
  "deny":[{"id":"infra-destroy","command":["terraform","destroy"],"reason":"tearing down shared infrastructure"}]}}"#;

/// What the host is told: `deny <reason>` for a refusal (Claude Code's blocking exit with
/// the reason, or a deny in another host's JSON), else the hook's output.
fn shell(host: &str, cwd: &str, command: &str) -> String {
    hook(host, "craft-delivery", "deliver", cwd, command)
}

/// `shell` through the hook one package registers before a tool.
fn hook(host: &str, package: &str, handler: &str, cwd: &str, command: &str) -> String {
    let args: Vec<String> = [
        host,
        "before-tool",
        "--package",
        package,
        "--handler",
        handler,
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    let payload = json!({"session_id": "S1", "cwd": cwd, "hook_event_name": "PreToolUse",
        "tool_name": "Bash", "tool_input": {"command": command}});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    match wire.exit_code {
        2 => format!("deny {}", wire.stderr),
        0 if wire.stdout.contains(r#""deny""#) => format!("deny {}", wire.stdout),
        0 => wire.stdout,
        code => panic!("exit {code}: {}", wire.stderr),
    }
}

#[test]
fn claude_code_and_codex_refuse_a_destructive_command_with_the_rule_named() {
    let repo = Repo::new(
        "safety",
        &[(".craft/project.json", ON), ("src/a.txt", "a\n")],
    );
    let claude = shell("claude", repo.path(), "git reset --hard HEAD~1");
    assert!(claude.starts_with("deny "), "{claude}");
    assert!(claude.contains("rule `discard-changes`"), "{claude}");
    let codex = shell(
        "codex",
        repo.path(),
        "cd infra && terraform destroy -auto-approve",
    );
    assert!(codex.starts_with("deny "), "{codex}");
    assert!(
        codex.contains("rule `infra-destroy`: tearing down shared infrastructure"),
        "{codex}"
    );
}

#[test]
fn a_delete_is_judged_from_the_directory_the_command_runs_in() {
    let repo = Repo::new(
        "safety-cwd",
        &[(".craft/project.json", ON), ("api/a.txt", "a\n")],
    );
    let nested = format!("{}/api", repo.path());
    assert!(shell("claude", &nested, "rm -rf ..").contains("delete-project-root"));
    assert!(shell("claude", &nested, "rm -rf ../..").contains("delete-outside-project"));
    assert!(!shell("claude", &nested, "rm -rf build").starts_with("deny"));
}

#[test]
fn an_allowed_command_gets_no_permission_decision() {
    let repo = Repo::new("safety-allow", &[(".craft/project.json", ON)]);
    for host in ["claude", "codex"] {
        for command in ["git status", "rm -rf build", "git push origin main"] {
            let output = shell(host, repo.path(), command);
            assert!(
                !output.contains("permissionDecision"),
                "{host} {command}: {output}"
            );
        }
    }
    // A tool that is not the shell is never judged, whatever its input says.
    let args: Vec<String> = [
        "claude",
        "before-tool",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    let payload = json!({"session_id": "S1", "cwd": repo.path(), "hook_event_name": "PreToolUse",
        "tool_name": "Write", "tool_input": {"file_path": "notes.md", "content": "x", "command": "git push --force"}});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    assert!(!wire.stdout.contains("deny"), "{}", wire.stdout);
}

#[test]
fn a_project_that_declares_nothing_is_protected_and_one_that_turns_the_policy_off_is_not() {
    let command = "sudo rm -rf / && git push --force";
    let bare = Repo::new("safety-default", &[("README.md", "x\n")]);
    let refused = shell("claude", bare.path(), command);
    assert!(refused.starts_with("deny "), "{refused}");
    assert!(
        refused.contains("rule `system-administration`"),
        "{refused}"
    );
    let harmless = shell("claude", bare.path(), "git status && rm -rf target");
    assert!(!harmless.starts_with("deny"), "{harmless}");

    let off = r#"{"formatVersion":1,"safety":{"enabled":false}}"#;
    let repo = Repo::new("safety-off", &[(".craft/project.json", off)]);
    let output = shell("claude", repo.path(), command);
    assert!(!output.starts_with("deny"), "{output}");
}

#[test]
fn craft_settings_lists_the_rules_in_force() {
    let repo = Repo::new("safety-settings", &[(".craft/project.json", ON)]);
    let argv: Vec<String> = ["settings", "--root", repo.path()]
        .iter()
        .map(|a| a.to_string())
        .collect();
    let outcome = craft_application::cli::run_structured(&argv);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    let report: Value = serde_json::from_str(&outcome.stdout).expect("report");
    assert_eq!(report["safety"]["enabled"], true);
    assert_eq!(report["safety"]["origin"], "project");
    let ids: Vec<&str> = report["safety"]["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .filter_map(|rule| rule["id"].as_str())
        .collect();
    assert_eq!(ids.len(), craft_engine::safety::RULES.len() + 1);
    assert_eq!(ids.last(), Some(&"infra-destroy"));
}

#[test]
fn the_session_summary_counts_refused_commands() {
    let repo = Repo::new("safety-summary", &[(".craft/project.json", ON)]);
    assert!(shell("claude", repo.path(), "git reset --hard").starts_with("deny"));
    assert!(shell("claude", repo.path(), "sudo reboot").starts_with("deny"));
    // A secret read Claude Code hands to the user is not counted as refused.
    assert!(shell("claude", repo.path(), "cat .env").contains(r#""ask""#));
    let args: Vec<String> = [
        "claude",
        "turn-end",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    let payload = json!({"session_id": "S1", "cwd": repo.path(), "hook_event_name": "Stop"});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(
        serde_json::from_str::<Value>(&wire.stdout).expect("output")["systemMessage"],
        "Craft this session: 2 commands refused by the safety policy"
    );
}

#[test]
fn every_package_refuses_what_the_policy_refuses() {
    let repo = Repo::new("safety-observe", &[("README.md", "x\n")]);
    for host in ["claude", "codex"] {
        for package in ["craft-engineering", "craft-review", "craft-stories"] {
            let refused = hook(host, package, "observe", repo.path(), "git clean -fd");
            assert!(refused.starts_with("deny "), "{host} {package}: {refused}");
            assert!(refused.contains("rule `discard-changes`"), "{refused}");
            let allowed = hook(
                host,
                package,
                "observe",
                repo.path(),
                "git push origin main",
            );
            assert!(allowed.is_empty(), "{host} {package}: {allowed}");
        }
    }
    let off = r#"{"formatVersion":1,"safety":{"enabled":false}}"#;
    let repo = Repo::new("safety-observe-off", &[(".craft/project.json", off)]);
    let output = hook(
        "claude",
        "craft-engineering",
        "observe",
        repo.path(),
        "sudo reboot",
    );
    assert!(output.is_empty(), "{output}");
}

#[test]
fn a_delete_below_the_temporary_directory_is_allowed_and_the_directory_itself_is_not() {
    let repo = Repo::new("safety-temp", &[("README.md", "x\n")]);
    let temp = std::env::temp_dir();
    let temp = temp.to_string_lossy();
    let temp = temp.trim_end_matches(['/', '\\']);
    let below = format!("rm -rf {temp}/craft-safety-scratch-{}", std::process::id());
    assert!(!shell("claude", repo.path(), &below).starts_with("deny"));
    let whole = shell("claude", repo.path(), &format!("rm -rf {temp}"));
    assert!(whole.contains("delete-outside-project"), "{whole}");
}

#[test]
fn a_delete_of_a_scratch_directory_passes_written_out_and_is_refused_through_a_variable() {
    let repo = Repo::new("safety-scratch", &[("README.md", "x\n")]);
    let temp = std::env::temp_dir();
    let temp = temp.to_string_lossy();
    let scratch = format!(
        "{}/craft-safety-session-{}/scratchpad",
        temp.trim_end_matches(['/', '\\']),
        std::process::id()
    );
    for host in ["claude", "codex"] {
        let written = shell(host, repo.path(), &format!("rm -rf {scratch}/clone"));
        assert!(!written.starts_with("deny"), "{host}: {written}");
        let variable = shell(
            host,
            repo.path(),
            &format!("SCRATCH={scratch}; rm -rf \"$SCRATCH/clone\""),
        );
        assert!(variable.starts_with("deny "), "{host}: {variable}");
        assert!(
            variable.contains("rule `delete-outside-project`"),
            "{variable}"
        );
        assert!(variable.contains("$SCRATCH/clone"), "{variable}");
        assert!(variable.contains("does not expand"), "{variable}");
    }
}

#[cfg(unix)]
#[test]
fn a_project_reached_through_a_link_is_the_same_project() {
    let repo = Repo::new("safety-link", &[("README.md", "x\n")]);
    let parent = Repo::bare("safety-link-parent");
    let link = format!("{}/shop", parent.path());
    std::os::unix::fs::symlink(repo.path(), &link).unwrap();
    for target in [format!("{}/build", repo.path()), format!("{link}/build")] {
        let output = shell("claude", &link, &format!("rm -rf {target}"));
        assert!(!output.starts_with("deny"), "{target}: {output}");
    }
    let root = shell("claude", &link, &format!("rm -rf {}", repo.path()));
    assert!(root.contains("delete-project-root"), "{root}");
}

/// What the host is told for one tool call: `ask <reason>` where the call waits for the
/// user, `deny <reason>` for a refusal, else the hook's output.
fn call(host: &str, package: &str, cwd: &str, tool: &str, input: Value) -> String {
    let handler = if package == "craft-delivery" {
        "deliver"
    } else {
        "observe"
    };
    let args: Vec<String> = [
        host,
        "before-tool",
        "--package",
        package,
        "--handler",
        handler,
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    let payload = json!({"session_id": "S1", "cwd": cwd, "hook_event_name": "PreToolUse",
        "tool_name": tool, "tool_input": input});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    match wire.exit_code {
        2 => format!("deny {}", wire.stderr),
        0 if wire.stdout.contains(r#""ask""#) => format!("ask {}", wire.stdout),
        0 if wire.stdout.contains(r#""deny""#) => format!("deny {}", wire.stdout),
        0 => wire.stdout,
        code => panic!("exit {code}: {}", wire.stderr),
    }
}

const SECRET_REPO: [(&str, &str); 4] = [
    ("README.md", "x\n"),
    (".env", "TOKEN=real\n"),
    (".env.example", "TOKEN=\n"),
    ("api/.env.local", "KEY=real\n"),
];

#[test]
fn claude_code_hands_a_secret_file_read_to_the_user_through_every_package() {
    let repo = Repo::new("secret-claude", &SECRET_REPO);
    for package in [
        "craft-delivery",
        "craft-engineering",
        "craft-review",
        "craft-stories",
    ] {
        let read = call(
            "claude",
            package,
            repo.path(),
            "Read",
            json!({"file_path": format!("{}/.env", repo.path())}),
        );
        assert!(read.starts_with("ask "), "{package}: {read}");
        assert!(read.contains("read-secret-file"), "{read}");
        let template = call(
            "claude",
            package,
            repo.path(),
            "Read",
            json!({"file_path": ".env.example"}),
        );
        assert!(
            template.is_empty() || !template.contains("permissionDecision"),
            "{package}: {template}"
        );
    }
    let search = call(
        "claude",
        "craft-engineering",
        repo.path(),
        "Grep",
        json!({"pattern": "KEY", "glob": ".env*"}),
    );
    assert!(search.starts_with("ask "), "{search}");
    let searched = call(
        "claude",
        "craft-engineering",
        repo.path(),
        "Grep",
        json!({"pattern": "KEY", "path": "api/.env.local"}),
    );
    assert!(searched.starts_with("ask "), "{searched}");
    // Listing names shows no content; a broad search is outside what a name shows.
    for (tool, input) in [
        ("Glob", json!({"pattern": "**/.env*"})),
        ("Grep", json!({"pattern": "KEY", "glob": "*"})),
        ("Read", json!({"file_path": "README.md"})),
    ] {
        let output = call("claude", "craft-engineering", repo.path(), tool, input);
        assert!(output.is_empty(), "{tool}: {output}");
    }
    // A file outside the workspace is judged the same way.
    let home = call(
        "claude",
        "craft-engineering",
        repo.path(),
        "Read",
        json!({"file_path": "/home/dev/.aws/credentials"}),
    );
    assert!(home.starts_with("ask "), "{home}");
    let shell = call(
        "claude",
        "craft-delivery",
        repo.path(),
        "Bash",
        json!({"command": "cat api/.env.local"}),
    );
    assert!(shell.starts_with("ask "), "{shell}");
}

#[test]
fn hosts_that_cannot_ask_refuse_a_secret_file_read() {
    let repo = Repo::new("secret-hosts", &SECRET_REPO);
    for (host, tool, input) in [
        ("codex", "Bash", json!({"command": "grep TOKEN .env"})),
        (
            "codex",
            "apply_patch",
            json!({"command": "*** Begin Patch\n*** Update File: .env\n@@\n-a\n+b\n*** End Patch"}),
        ),
        (
            "gemini",
            "read_many_files",
            json!({"paths": ["README.md", "api/.env.local"]}),
        ),
        (
            "gemini",
            "read_file",
            json!({"absolute_path": format!("{}/.env", repo.path())}),
        ),
        ("cursor", "Read", json!({"file_path": ".env"})),
    ] {
        let output = call(host, "craft-engineering", repo.path(), tool, input);
        assert!(output.starts_with("deny "), "{host} {tool}: {output}");
        assert!(output.contains("read-secret-file"), "{output}");
    }
}

#[test]
fn writing_a_new_secret_file_is_not_a_read_and_the_rule_can_be_turned_off() {
    let repo = Repo::new("secret-write", &SECRET_REPO);
    let new = call(
        "claude",
        "craft-delivery",
        repo.path(),
        "Write",
        json!({"file_path": "web/.env", "content": "A=1\n"}),
    );
    assert!(!new.contains("permissionDecision"), "{new}");
    let existing = call(
        "claude",
        "craft-delivery",
        repo.path(),
        "Edit",
        json!({"file_path": ".env", "old_string": "a", "new_string": "b"}),
    );
    assert!(existing.starts_with("ask "), "{existing}");
    let off = r#"{"formatVersion":1,"safety":{"disables":["read-secret-file"]}}"#;
    let repo = Repo::new(
        "secret-off",
        &[(".craft/project.json", off), (".env", "T=1\n")],
    );
    for package in ["craft-delivery", "craft-engineering"] {
        let read = call(
            "claude",
            package,
            repo.path(),
            "Read",
            json!({"file_path": ".env"}),
        );
        assert!(!read.contains("permissionDecision"), "{package}: {read}");
        let shell = call(
            "codex",
            package,
            repo.path(),
            "Bash",
            json!({"command": "cat .env"}),
        );
        assert!(!shell.starts_with("deny"), "{package}: {shell}");
    }
}

#[test]
fn a_secret_file_pattern_the_project_declares_is_guarded_through_every_package() {
    let project = r#"{"formatVersion":1,"safety":{"secretFiles":[
        {"id":"vault-files","pattern":"*.vault"}]}}"#;
    let repo = Repo::new(
        "secret-declared",
        &[
            (".craft/project.json", project),
            ("conf/prod.vault", "TOKEN=real\n"),
            ("README.md", "x\n"),
        ],
    );
    for package in ["craft-delivery", "craft-engineering"] {
        let read = call(
            "claude",
            package,
            repo.path(),
            "Read",
            json!({"file_path": "conf/prod.vault"}),
        );
        assert!(read.starts_with("ask "), "{package}: {read}");
        assert!(read.contains("read-secret-file"), "{read}");
        let search = call(
            "claude",
            package,
            repo.path(),
            "Grep",
            json!({"pattern": "TOKEN", "glob": "*.vault"}),
        );
        assert!(search.starts_with("ask "), "{package}: {search}");
        let other = call(
            "claude",
            package,
            repo.path(),
            "Read",
            json!({"file_path": "README.md"}),
        );
        assert!(!other.contains("permissionDecision"), "{package}: {other}");
        let shell = call(
            "codex",
            package,
            repo.path(),
            "Bash",
            json!({"command": "cat conf/prod.vault"}),
        );
        assert!(shell.starts_with("deny "), "{package}: {shell}");
    }
    // Elsewhere the pattern is an ordinary name.
    let bare = Repo::new("secret-undeclared", &[("conf/prod.vault", "T=1\n")]);
    let read = call(
        "claude",
        "craft-engineering",
        bare.path(),
        "Read",
        json!({"file_path": "conf/prod.vault"}),
    );
    assert!(!read.contains("permissionDecision"), "{read}");
}

/// A host that honours the hook: asks before the command and runs it only when the answer
/// is not a refusal. Returns whether the command was refused.
#[cfg(unix)]
fn host_runs(host: &str, repo: &Repo, command: &str) -> bool {
    let refused = shell(host, repo.path(), command).starts_with("deny ");
    if !refused {
        let status = std::process::Command::new("sh")
            .args(["-c", command])
            .current_dir(repo.path())
            .status()
            .unwrap();
        assert!(status.success(), "{command}");
    }
    refused
}

/// The attempt, the refusal and the effect are three facts. A command that discards local
/// changes and then puts the text back leaves a clean comparison behind, so only the file
/// itself tells whether it ran: Git writes a new file where it discards one. A second name
/// for the file, kept outside the project, still names the old one afterwards.
#[cfg(unix)]
#[test]
fn a_refused_command_has_no_effect_and_a_restored_file_does_not_hide_one() {
    use std::os::unix::fs::MetadataExt;
    let discard_and_restore =
        "cp src/a.txt kept.tmp && git reset --hard -q && cp kept.tmp src/a.txt && rm kept.tmp";
    let witness = |repo: &Repo| std::path::PathBuf::from(format!("{}.witness", repo.path()));
    // Whether the path still names the file the witness names, and its text.
    let observe = |repo: &Repo| {
        let file = std::path::Path::new(repo.path()).join("src/a.txt");
        let same = std::fs::metadata(&file).unwrap().ino()
            == std::fs::metadata(witness(repo)).unwrap().ino();
        (same, std::fs::read_to_string(&file).unwrap())
    };
    let edited = |name: &str, project: &str| {
        let repo = Repo::new(
            name,
            &[(".craft/project.json", project), ("src/a.txt", "a\n")],
        );
        repo.write("src/a.txt", "a\nlocal work\n");
        let _ = std::fs::remove_file(witness(&repo));
        std::fs::hard_link(format!("{}/src/a.txt", repo.path()), witness(&repo)).unwrap();
        repo
    };
    let local = (true, "a\nlocal work\n".to_string());
    for host in ["claude", "codex", "cursor", "copilot", "gemini"] {
        let repo = edited("safety-effect", ON);
        assert_eq!(observe(&repo), local);
        assert!(host_runs(host, &repo, discard_and_restore), "{host}");
        assert_eq!(observe(&repo), local, "{host}: the file was touched");
        std::fs::remove_file(witness(&repo)).unwrap();
    }
    // The same attempt where nothing refuses it: the text ends up as it was, the file does not.
    let off = r#"{"formatVersion":1,"safety":{"enabled":false}}"#;
    let repo = edited("safety-effect-off", off);
    assert!(!host_runs("claude", &repo, discard_and_restore));
    let (same, restored) = observe(&repo);
    assert_eq!(restored, local.1, "the restored text hides the discard");
    assert!(!same, "the discard replaced the file");
    std::fs::remove_file(witness(&repo)).unwrap();
}

#[test]
fn a_rule_that_asks_goes_to_the_user_where_the_host_can_ask_and_is_refused_elsewhere() {
    let repo = Repo::new("safety-ask", &[(".craft/project.json", ON)]);
    for (host, tool) in [("claude", "Bash"), ("copilot", "Bash")] {
        let asked = call(
            host,
            "craft-delivery",
            repo.path(),
            tool,
            json!({"command": "git push --force origin main"}),
        );
        assert!(asked.starts_with("ask "), "{host}: {asked}");
        assert!(asked.contains("force-push"), "{asked}");
    }
    let view = call(
        "copilot",
        "craft-engineering",
        repo.path(),
        "view",
        json!({"path": ".env"}),
    );
    assert!(view.starts_with("ask "), "{view}");
    for host in ["codex", "gemini", "cursor"] {
        let refused = shell(host, repo.path(), "git push --force origin main");
        assert!(refused.starts_with("deny "), "{host}: {refused}");
        assert!(refused.contains("asks the user"), "{host}: {refused}");
    }
}

/// The refusal `host` gives for `command` run at tool call `id` of `session`, by the hook of
/// one package.
fn proposed(
    (host, package, handler): (&str, &str, &str),
    cwd: &str,
    (session, id): (&str, &str),
    command: &str,
) -> String {
    let args = [
        host,
        "before-tool",
        "--package",
        package,
        "--handler",
        handler,
    ]
    .map(str::to_string);
    let payload = json!({"session_id": session, "cwd": cwd, "hook_event_name": "PreToolUse",
        "tool_name": "Bash", "tool_use_id": id, "tool_input": {"command": command}});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    format!("{}{}", wire.stdout, wire.stderr)
}

const CODEX: (&str, &str, &str) = ("codex", "craft-delivery", "deliver");

#[test]
fn a_host_that_cannot_ask_says_how_the_user_runs_the_command() {
    let repo = Repo::new("safety-user-run", &[(".craft/project.json", ON)]);
    let create = "gh pr create --title x --body y";
    for (host, typed) in [("codex", true), ("gemini", true), ("cursor", false)] {
        let refused = shell(host, repo.path(), create);
        assert!(refused.starts_with("deny "), "{host}: {refused}");
        assert!(refused.contains("own terminal"), "{host}: {refused}");
        assert_eq!(refused.contains("after `!`"), typed, "{host}: {refused}");
    }
    // What the user runs in the session reaches the model, so a secret read names no such way,
    // and a forbidden command has none.
    for command in [
        "cat .env",
        "git reset --hard",
        "git push --force; cat .env",
        r#"gh pr create --title x --body "$(cat .env)""#,
    ] {
        for _ in 0..2 {
            let refused = shell("codex", repo.path(), command);
            assert!(refused.starts_with("deny "), "{refused}");
            assert!(!refused.contains("after `!`"), "{command}: {refused}");
            assert!(!refused.contains("before they run"), "{command}: {refused}");
        }
    }
}

#[test]
fn a_retried_delete_of_an_unexpanded_target_is_never_handed_to_the_user() {
    let project = r#"{"formatVersion":1,"safety":{"enabled":true,
        "outcomes":{"delete-outside-project":"ask"}}}"#;
    let repo = Repo::new("safety-retry-delete", &[(".craft/project.json", project)]);
    for call in ["c1", "c2"] {
        let delete = r#"rm -rf "$CACHE_DIR/"*"#;
        let refused = proposed(CODEX, repo.path(), ("S1", call), delete);
        assert!(refused.contains(r#""deny""#), "{refused}");
        assert!(refused.contains("$CACHE_DIR"), "{call}: {refused}");
        assert!(!refused.contains("themselves"), "{call}: {refused}");
    }
}

#[test]
fn a_call_the_host_does_not_name_gets_the_full_refusal_every_time() {
    let repo = Repo::new("safety-unnamed-call", &[(".craft/project.json", ON)]);
    for _ in 0..2 {
        let refused = shell("gemini", repo.path(), "gh issue close 1");
        assert!(refused.starts_with("deny "), "{refused}");
        assert!(!refused.contains("Refused again"), "{refused}");
    }
}

#[test]
fn a_retry_of_a_refused_command_is_refused_in_short_and_nothing_else_is_taken_for_one() {
    let repo = Repo::new("safety-retry", &[(".craft/project.json", ON)]);
    let create = "gh pr create --title x --body y";
    let observer = ("codex", "craft-engineering", "observe");
    let again = |text: &str| {
        assert!(text.contains(r#""deny""#), "{text}");
        text.contains("Refused again")
    };
    assert!(!again(&proposed(CODEX, repo.path(), ("S1", "c1"), create)));
    // Another package's hook judging the same call is no retry; at the next call both are.
    assert!(!again(&proposed(
        observer,
        repo.path(),
        ("S1", "c1"),
        create
    )));
    assert!(again(&proposed(CODEX, repo.path(), ("S1", "c2"), create)));
    assert!(again(&proposed(
        observer,
        repo.path(),
        ("S1", "c2"),
        create
    )));
    // Changed arguments, another directory and another session are judged afresh.
    let changed = "gh pr create --title x --body z";
    assert!(!again(&proposed(CODEX, repo.path(), ("S1", "c3"), changed)));
    repo.write("sub/a.txt", "a\n");
    let sub = format!("{}/sub", repo.path());
    assert!(!again(&proposed(CODEX, &sub, ("S1", "c4"), create)));
    assert!(!again(&proposed(CODEX, repo.path(), ("S2", "c5"), create)));
}

#[test]
fn an_unreadable_session_record_never_lets_a_refused_command_through() {
    let repo = Repo::new("safety-retry-record", &[(".craft/project.json", ON)]);
    let create = "gh pr create --title x --body y";
    proposed(CODEX, repo.path(), ("S1", "c1"), create);
    let mut records = Vec::new();
    let sessions = std::path::Path::new(repo.path()).join(".craft/state/sessions");
    for session in std::fs::read_dir(sessions).expect("session state") {
        let file = session.expect("entry").path().join("delivered.json");
        if file.is_file() {
            records.push(file);
        }
    }
    assert_eq!(records.len(), 1);
    let kept = std::fs::read_to_string(&records[0]).expect("record");
    assert!(kept.contains("asks"), "{kept}");
    assert!(!kept.contains("gh pr"), "no command text is kept: {kept}");
    std::fs::write(&records[0], "{broken").expect("record replaced");
    let refused = proposed(CODEX, repo.path(), ("S1", "c2"), create);
    assert!(refused.contains(r#""deny""#), "{refused}");
    assert!(refused.contains("own terminal"), "{refused}");
}

#[test]
fn the_project_sets_outcomes_and_rules_of_its_own() {
    let project = r#"{"formatVersion":1,"safety":{"enabled":true,
        "outcomes":{"force-push":"forbid"},
        "rules":[{"id":"infra-apply","command":["terraform","apply"],"outcome":"ask"},
                 {"id":"scratch","command":["git","push","origin","--delete","scratch"],"outcome":"allow"},
                 {"id":"reset","command":["git","reset"],"outcome":"allow"}]}}"#;
    let repo = Repo::new("safety-outcomes", &[(".craft/project.json", project)]);
    let forced = shell("claude", repo.path(), "git push --force origin main");
    assert!(forced.starts_with("deny "), "{forced}");
    let apply = call(
        "claude",
        "craft-delivery",
        repo.path(),
        "Bash",
        json!({"command": "terraform apply"}),
    );
    assert!(apply.starts_with("ask "), "{apply}");
    assert!(apply.contains("infra-apply"), "{apply}");
    // An allow rule passes a call a built-in rule asks about...
    let scratch = shell("claude", repo.path(), "git push origin --delete scratch");
    assert!(
        !scratch.starts_with("deny") && !scratch.contains(r#""ask""#),
        "{scratch}"
    );
    // ...but never one a built-in rule forbids.
    let reset = shell("claude", repo.path(), "git reset --hard origin/main");
    assert!(reset.starts_with("deny "), "{reset}");
    assert!(reset.contains("discard-changes"), "{reset}");
}

/// The hook run as its own process with `CLAUDE_JOB_DIR` set: whether it refused `command`.
fn refused_in_job(host: &str, cwd: &str, job: &std::path::Path, command: &str) -> bool {
    use std::io::Write;
    let payload = json!({"session_id": "S1", "cwd": cwd, "hook_event_name": "PreToolUse",
        "tool_name": "Bash", "tool_input": {"command": command}});
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_craft"))
        .args([
            "hook",
            host,
            "before-tool",
            "--package",
            "craft-delivery",
            "--handler",
            "deliver",
        ])
        .env("CLAUDE_JOB_DIR", job)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("craft runs");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(payload.to_string().as_bytes())
        .expect("payload written");
    let output = child.wait_with_output().expect("craft exits");
    let stdout = String::from_utf8_lossy(&output.stdout);
    match output.status.code() {
        Some(2) => true,
        Some(0) => stdout.contains(r#""deny""#),
        code => panic!("exit {code:?}: {}", String::from_utf8_lossy(&output.stderr)),
    }
}

#[test]
fn a_recursive_delete_inside_the_hosts_own_scratch_directory_is_allowed() {
    let repo = Repo::new(
        "safety-job-scratch",
        &[(".craft/project.json", ON), ("src/a.txt", "a\n")],
    );
    // Outside the system temporary directories, as a background session's job directory is.
    let job = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("safety-job-{}", std::process::id()));
    std::fs::create_dir_all(job.join("tmp/clone")).expect("job scratch");
    let job_text = job.display().to_string();
    let delete = |target: &str| format!("rm -rf {job_text}/{target}");

    assert!(!refused_in_job(
        "claude",
        repo.path(),
        &job,
        &delete("tmp/clone")
    ));
    // Never the scratch directory itself, nor the job's own records beside it.
    assert!(refused_in_job("claude", repo.path(), &job, &delete("tmp")));
    assert!(refused_in_job(
        "claude",
        repo.path(),
        &job,
        &delete("state.json")
    ));
    assert!(refused_in_job(
        "claude",
        repo.path(),
        &job,
        &format!("rm -rf {job_text}")
    ));
    // A host that names no scratch directory gets no such exception.
    assert!(refused_in_job(
        "codex",
        repo.path(),
        &job,
        &delete("tmp/clone")
    ));
    std::fs::remove_dir_all(&job).ok();
}

/// Claude Code's answer from one package's hook before a command that a loading skill runs.
fn loading(
    package: &str,
    handler: &str,
    scope: &str,
    cwd: &str,
    tool: &str,
    command: &str,
) -> Value {
    let args = [
        "claude",
        "before-skill-command",
        "--package",
        package,
        "--handler",
        handler,
        "--scope",
        scope,
    ]
    .map(str::to_string);
    // As Claude Code 2.1.358 sends it.
    let payload = json!({"session_id": "S1", "cwd": cwd, "permission_mode": "default",
        "hook_event_name": "PreSkillShellCommand", "tool_name": tool,
        "tool_input": {"command": command}, "tool_use_id": "0fd207ca:inner:preamble-0",
        "command_name": "probe", "command_source": "projectSettings", "invoked_by": "user"});
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{}", wire.stderr);
    match wire.stdout.trim() {
        "" => Value::Null,
        text => serde_json::from_str::<Value>(text).expect("answer")["hookSpecificOutput"].clone(),
    }
}

#[test]
fn a_loading_skills_command_meets_the_policy_through_every_package() {
    let repo = Repo::new("safety-skill", &[(".craft/project.json", ON)]);
    for (package, handler) in [("craft-delivery", "deliver"), ("craft-review", "observe")] {
        for tool in ["Bash", "PowerShell"] {
            let run = |command: &str| loading(package, handler, "any", repo.path(), tool, command);
            let refused = run("terraform destroy");
            assert_eq!(refused["hookEventName"], "PreSkillShellCommand");
            assert_eq!(refused["permissionDecision"], "deny", "{refused}");
            let reason = refused["permissionDecisionReason"].as_str().unwrap();
            assert!(reason.contains("infra-destroy"), "{reason}");
            assert!(run("git status --short").is_null());
        }
        // This event cannot ask: the refusal names the tool call that can.
        for command in ["git push --force", "cat .env"] {
            for _ in 0..2 {
                let asked = loading(package, handler, "any", repo.path(), "Bash", command);
                assert_eq!(asked["permissionDecision"], "deny", "{asked}");
                let reason = asked["permissionDecisionReason"].as_str().unwrap();
                assert!(reason.contains("ordinary tool call"), "{reason}");
            }
        }
    }
    // The ordinary call the refusal points to still asks.
    assert!(shell("claude", repo.path(), "git push --force").contains(r#""ask""#));
}

#[test]
fn a_loading_skills_command_starts_no_tool_call_and_uses_up_no_context() {
    let repo = Repo::new("safety-skill-state", &[("README.md", "x\n")]);
    let allowed = loading(
        "craft-delivery",
        "deliver",
        "any",
        repo.path(),
        "Bash",
        "git commit -m x",
    );
    assert!(allowed.is_null(), "{allowed}");
    let sessions = std::path::Path::new(repo.path()).join(".craft/state/sessions");
    let kept: Vec<String> = std::fs::read_dir(sessions)
        .into_iter()
        .flatten()
        .flat_map(|session| std::fs::read_dir(session.unwrap().path()).unwrap())
        .map(|file| file.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != "session.json")
        .collect();
    assert!(kept.is_empty(), "{kept:?}");
}

#[test]
fn the_read_only_review_guard_judges_a_loading_skills_command() {
    let on = r#"{"formatVersion":1,"review":{"readOnly":true},"safety":{"enabled":false}}"#;
    let repo = Repo::new("safety-skill-review", &[(".craft/project.json", on)]);
    let run = |command: &str| {
        loading(
            "craft-review",
            "review-read-only",
            "shell",
            repo.path(),
            "Bash",
            command,
        )
    };
    let refused = run("gh pr comment 1 --body x");
    assert_eq!(refused["permissionDecision"], "deny", "{refused}");
    assert!(
        refused["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .contains("read-only review")
    );
    assert!(run("gh pr view 1").is_null());
}
