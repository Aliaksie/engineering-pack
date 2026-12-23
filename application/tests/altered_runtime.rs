//! A package whose bundled runtime is not the one its manifest names: said at session start,
//! with the hooks still answering and nobody's configuration changed.
mod support;

use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use support::Repo;

/// One test at a time: on Linux a process another test starts while an executable is being
/// written keeps it open for writing, and running it then fails.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The package and home beside a repository, removed with it: the package holds an executable.
struct Beside(PathBuf);

impl Drop for Beside {
    fn drop(&mut self) {
        for name in ["package", "home"] {
            let _ = fs::remove_dir_all(self.0.with_extension(name));
        }
    }
}

/// This build installed as the delivery package of `version` beside `repo`; returns its runtime.
fn installed(repo: &Repo, version: &str) -> PathBuf {
    let package = PathBuf::from(repo.path()).with_extension("package");
    let _ = fs::remove_dir_all(&package);
    support::installed_bundle(&package, version);
    let native = package.join("support/native-bin");
    let runtime = native.join("test-target/native-bin/craft");
    fs::copy(env!("CARGO_BIN_EXE_craft"), &runtime).unwrap();
    let file = native.join("runtime.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    manifest["artifacts"][0]["sha256"] = json!(craft_engine::hash(&fs::read(&runtime).unwrap()));
    fs::write(&file, manifest.to_string()).unwrap();
    runtime
}

/// One Claude hook of the delivery package run by `runtime`, its answer as printed.
fn hook(repo: &Repo, runtime: &Path, lifecycle: &str, extra: Value) -> String {
    let mut payload = json!({"session_id": "altered-1", "cwd": repo.path()});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    let home = PathBuf::from(repo.path()).with_extension("home");
    let mut child = Command::new(runtime)
        .args(["hook", "claude", lifecycle, "--package", "craft-delivery"])
        .args(["--handler", "deliver", "--scope", "any"])
        .current_dir(repo.path())
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("CRAFT_ORGANIZATION_CONFIG", home.join("none.json"))
        .env("CRAFT_EVIDENCE_WARM", "0")
        .env_remove("CRAFT_PACKAGE_ROOT")
        .env_remove("CLAUDE_PROJECT_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(payload.to_string().as_bytes()).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn started(repo: &Repo, runtime: &Path) -> String {
    hook(repo, runtime, "session-start", json!({"source": "startup"}))
}

const NOTICE: &str = "does not match its package's checksum";

#[test]
fn a_changed_runtime_is_named_at_session_start_and_goes_on_answering() {
    let _alone = ALONE.lock().unwrap_or_else(|held| held.into_inner());
    let current = env!("CARGO_PKG_VERSION");
    let config = r#"{"formatVersion":1,"safety":{"enabled":true}}"#;
    let repo = Repo::new("altered-runtime", &[(".craft/project.json", config)]);
    let _beside = Beside(repo.root.clone());
    let home = PathBuf::from(repo.path()).with_extension("home");
    let preferences = home.join(".config/craft/preferences.json");
    fs::create_dir_all(preferences.parent().unwrap()).unwrap();
    fs::write(&preferences, r#"{"formatVersion":1}"#).unwrap();

    let runtime = installed(&repo, current);
    assert!(!started(&repo, &runtime).contains(NOTICE), "as built");
    assert!(
        !started(&repo, Path::new(env!("CARGO_BIN_EXE_craft"))).contains(NOTICE),
        "a development build has no package to compare with"
    );

    // Bytes after the executable's own leave it runnable. A new file takes its place, as an
    // update does it: macOS can kill an executable changed in place after it ran.
    let changed = runtime.with_extension("new");
    let mut bytes = fs::read(&runtime).unwrap();
    bytes.push(b'x');
    fs::write(&changed, bytes).unwrap();
    fs::set_permissions(&changed, fs::metadata(&runtime).unwrap().permissions()).unwrap();
    fs::rename(&changed, &runtime).unwrap();
    let answer: Value = serde_json::from_str(&started(&repo, &runtime)).unwrap();
    let shown = answer["systemMessage"].as_str().unwrap();
    assert!(
        shown.contains(NOTICE) && shown.contains("changed after the build"),
        "{shown}"
    );
    let told = answer["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        told.contains(NOTICE) && told.contains("Tell the user"),
        "{told}"
    );

    // Later hooks do not repeat it, and the safety policy still holds.
    let prompt = hook(
        &repo,
        &runtime,
        "before-prompt",
        json!({"prompt": "explain main"}),
    );
    assert!(!prompt.contains(NOTICE), "{prompt}");
    let push = json!({"tool_name": "Bash", "tool_input": {"command": "git push --force"}});
    let refused = hook(&repo, &runtime, "before-tool", push);
    assert!(refused.contains("force-push"), "{refused}");

    assert_eq!(
        fs::read_to_string(&preferences).unwrap(),
        r#"{"formatVersion":1}"#
    );
    let project = Path::new(repo.path()).join(".craft/project.json");
    assert_eq!(fs::read_to_string(project).unwrap(), config);
}

#[test]
fn a_runtime_of_another_version_names_both() {
    let _alone = ALONE.lock().unwrap_or_else(|held| held.into_inner());
    let repo = Repo::new("mixed-runtime", &[("README.md", "x\n")]);
    let _beside = Beside(repo.root.clone());
    // The package's manifest arrived, its executable did not: another version's still runs.
    let runtime = installed(&repo, "9.9.9");
    let manifest = runtime.ancestors().nth(3).unwrap().join("runtime.json");
    let text = fs::read_to_string(&manifest).unwrap();
    let digest = craft_engine::hash(&fs::read(&runtime).unwrap());
    fs::write(
        &manifest,
        text.replace(&digest, &craft_engine::hash(b"new")),
    )
    .unwrap();
    let answer = started(&repo, &runtime);
    let versions = format!(
        "the package is 9.9.9 and the runtime {}",
        env!("CARGO_PKG_VERSION")
    );
    assert!(
        answer.contains(NOTICE) && answer.contains(&versions),
        "{answer}"
    );
}
