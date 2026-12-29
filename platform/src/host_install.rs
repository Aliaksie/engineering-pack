//! Read-only observations of how hosts installed Craft: their install records, settings and
//! configuration files, and each installed bundle's launcher and native runtime. Nothing is
//! written, started or fetched; values that could hold secrets are never returned, only paths,
//! identifiers, booleans, versions and counts.
use crate::{documents, files, providers::config};
use serde_json::{Map, Value, json};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

mod package_files;
pub use package_files::package_files;

/// How large a host record or configuration file is read.
const RECORD_BYTES: usize = 4 * 1024 * 1024;
/// How large a bundled native runtime is hashed.
const BINARY_BYTES: usize = 256 * 1024 * 1024;

fn home() -> Option<PathBuf> {
    std::env::home_dir()
}

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// A JSON file: `Ok(None)` when absent, an error text when unreadable or not JSON.
fn json_file(path: &Path) -> Result<Option<Value>, String> {
    match files::read_bounded(path, RECORD_BYTES) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| format!("{} is not valid JSON", path.display())),
        Err(files::ReadError::Io(error)) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(format!("{} could not be read", path.display())),
    }
}

/// `{path, present, error?}` for a file that was looked at.
fn looked(path: &Path, present: bool, error: Option<String>) -> Value {
    let mut entry = json!({"path": path.to_string_lossy(), "present": present});
    if let Some(error) = error {
        entry["error"] = json!(error);
    }
    entry
}

/// The runtime artifact name this executable runs as: `darwin`/`linux`/`win32` and
/// `arm64`/`x64`, as bundles name them.
pub fn platform() -> (&'static str, &'static str) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    (os, arch)
}

/// Whether `path` holds an installed Craft bundle: it ships a native runtime manifest.
pub fn is_bundle(path: &Path) -> bool {
    path.join("support/native-bin/runtime.json").is_file()
}

/// The launcher and native runtime of a bundle for this platform: `{launcher, launcherPath,
/// packVersion, target, executable, sha256}` with `executable` and `sha256` as
/// `ok|missing|mismatch|…`. `launcherPath` is the launcher found, relative to the bundle:
/// `support/craft`, or `bin/craft` in a bundle installed by a release before 0.0.10.
pub fn bundle(path: &Path) -> Value {
    let launchers: [&str; 2] = if cfg!(windows) {
        ["support/craft.cmd", "bin/craft.cmd"]
    } else {
        ["support/craft", "bin/craft"]
    };
    let launcher = launchers
        .into_iter()
        .find(|launcher| path.join(launcher).is_file());
    let mut found = json!({"path": path.to_string_lossy(), "launcher": launcher.is_some()});
    if let Some(launcher) = launcher {
        found["launcherPath"] = json!(launcher);
    }
    let runtime = match json_file(&path.join("support/native-bin/runtime.json")) {
        Ok(Some(runtime)) => runtime,
        Ok(None) => {
            found["runtime"] = json!("missing");
            return found;
        }
        Err(error) => {
            found["runtime"] = json!("unreadable");
            found["error"] = json!(error);
            return found;
        }
    };
    found["runtime"] = json!("present");
    found["packVersion"] = runtime["packVersion"].clone();
    let (os, arch) = platform();
    let artifact = runtime["artifacts"].as_array().and_then(|artifacts| {
        artifacts
            .iter()
            .find(|a| a["platform"] == os && a["arch"] == arch)
    });
    let Some(artifact) = artifact else {
        found["executable"] = json!("unsupported-platform");
        return found;
    };
    found["target"] = artifact["target"].clone();
    found["binaryVersion"] = artifact["binaryVersion"].clone();
    let Some(relative) = artifact["executable"]
        .as_str()
        .filter(|r| craft_engine::valid_path(r))
    else {
        found["executable"] = json!("invalid-manifest");
        return found;
    };
    let binary = path.join("support/native-bin").join(relative);
    match files::read_bounded(&binary, BINARY_BYTES) {
        Ok(bytes) => {
            found["executable"] = json!(if runnable(&binary) {
                "ok"
            } else {
                "not-executable"
            });
            found["sha256"] = json!(if Some(craft_engine::hash(&bytes).as_str())
                == artifact["sha256"].as_str()
            {
                "ok"
            } else {
                "mismatch"
            });
        }
        Err(files::ReadError::Io(error)) if error.kind() == ErrorKind::NotFound => {
            found["executable"] = json!("missing");
        }
        Err(_) => found["executable"] = json!("unreadable"),
    }
    found
}

#[cfg(unix)]
fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    // The launcher sets the executable bit itself when it can; an owner-writable file passes.
    fs::metadata(path)
        .is_ok_and(|m| m.permissions().mode() & 0o100 != 0 || m.permissions().mode() & 0o200 != 0)
}

#[cfg(not(unix))]
fn runnable(_: &Path) -> bool {
    true
}

/// What the launchers find at the path a runtime override names: `relative` when it is not an
/// absolute path, so each hook resolves it for itself; `missing` when it is no file;
/// `not-executable` (POSIX) or `runnable`.
pub fn override_state(path: &Path) -> &'static str {
    if !path.is_absolute() {
        return "relative";
    }
    match std::fs::metadata(path) {
        Ok(found) if found.is_file() && executable(&found) => "runnable",
        Ok(found) if found.is_file() => "not-executable",
        _ => "missing",
    }
}

#[cfg(unix)]
fn executable(found: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    found.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    true
}

/// Shell hook commands in a Claude-shaped settings object: `hooks.<Event>[].hooks[].command`.
fn settings_commands(settings: &Value) -> Vec<String> {
    settings["hooks"]
        .as_object()
        .into_iter()
        .flat_map(|events| events.values())
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|group| group["hooks"].as_array())
        .flatten()
        .filter_map(|hook| hook["command"].as_str().map(str::to_owned))
        .collect()
}

/// The hook commands before a tool call, or before a command a loading Claude Code skill runs
/// (`PreSkillShellCommand`), of a settings or hook file that stop it when the
/// hook fails: `onFailure: "block"` (Claude Code, Codex) or `failClosed: true` (Cursor), under
/// `PreToolUse` or `preToolUse`, in a hook group or listed directly.
fn fail_closed(settings: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for event in ["PreToolUse", "preToolUse", "PreSkillShellCommand"] {
        for entry in settings["hooks"][event].as_array().into_iter().flatten() {
            let hooks = entry["hooks"]
                .as_array()
                .map_or(vec![entry], |h| h.iter().collect());
            for hook in hooks {
                if (hook["onFailure"] == "block" || hook["failClosed"] == true)
                    && let Some(command) = hook["command"].as_str()
                {
                    found.push(command.to_owned());
                }
            }
        }
    }
    found
}

/// A Claude settings file's `permissions.<outcome>` rules.
fn permission<'a>(settings: &'a Value, outcome: &str) -> Vec<&'a str> {
    settings["permissions"][outcome]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// How large one host rules or policy file is read.
const RULES_BYTES: usize = 256 * 1024;
/// How many rules or policy files one directory contributes.
const RULES_FILES: usize = 64;

/// The files with `extension` directly in `dir`, sorted, at most [`RULES_FILES`].
fn listed(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == extension) && path.is_file())
        .collect();
    found.sort();
    found.truncate(RULES_FILES);
    found
}

/// The administrator policy directory Gemini CLI reads on this platform.
fn gemini_admin() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\ProgramData\gemini-cli\policies")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/GeminiCli/policies")
    } else {
        PathBuf::from("/etc/gemini-cli/policies")
    }
}

/// The files that hold a host's own shell-command rules, each `{host, layer, path, loaded,
/// text}` or with an `error` in place of `text`: Codex `.rules` in its home and, loaded only
/// in a trusted project, the project's `.codex/rules`; Gemini CLI policy files of the user and
/// the administrator, and the project's `.gemini/policies`, which Gemini CLI does not load.
/// Claude's rules are in its settings layers, read by [`claude`].
pub fn command_rule_files(root: &Path, codex_trusted: bool) -> Vec<Value> {
    let codex = variable("CODEX_HOME").or_else(|| home().map(|h| h.join(".codex")));
    let gemini = home().map(|h| h.join(".gemini/policies"));
    let mut places: Vec<(&str, &str, PathBuf, &str, bool)> = Vec::new();
    if let Some(codex) = codex {
        places.push(("codex", "user", codex.join("rules"), "rules", true));
    }
    places.push((
        "codex",
        "project",
        root.join(".codex/rules"),
        "rules",
        codex_trusted,
    ));
    if let Some(gemini) = gemini {
        places.push(("gemini", "user", gemini, "toml", true));
    }
    places.push(("gemini", "admin", gemini_admin(), "toml", true));
    places.push((
        "gemini",
        "workspace",
        root.join(".gemini/policies"),
        "toml",
        false,
    ));
    let mut found = Vec::new();
    for (host, layer, dir, extension, loaded) in places {
        for path in listed(&dir, extension) {
            let mut entry = json!({
                "host": host, "layer": layer, "path": path.to_string_lossy(), "loaded": loaded,
            });
            match files::read_bounded(&path, RULES_BYTES) {
                Ok(bytes) => entry["text"] = json!(String::from_utf8_lossy(&bytes)),
                Err(_) => entry["error"] = json!(format!("{} could not be read", path.display())),
            }
            found.push(entry);
        }
    }
    found
}

/// Claude Code: the configuration directory, Craft bundles in the install record that apply
/// to `root` (user scope, or project/local scope for this project), and the settings layers
/// in precedence order (user, project, local) with their `enabledPlugins` and hook commands.
pub fn claude(root: &Path) -> Value {
    let Some(config) = variable("CLAUDE_CONFIG_DIR").or_else(|| home().map(|h| h.join(".claude")))
    else {
        return json!({"host": "claude", "installed": false, "reason": "no home directory"});
    };
    let plugins =
        variable("CLAUDE_CODE_PLUGIN_CACHE_DIR").unwrap_or_else(|| config.join("plugins"));
    let record = plugins.join("installed_plugins.json");
    let mut sources = Vec::new();
    let mut packages = Vec::new();
    match json_file(&record) {
        Ok(Some(installed)) => {
            sources.push(looked(&record, true, None));
            let root_text = root.to_string_lossy();
            for (id, entries) in installed["plugins"].as_object().into_iter().flatten() {
                for entry in entries.as_array().into_iter().flatten() {
                    let scope = entry["scope"].as_str().unwrap_or_default();
                    let applies = scope == "user"
                        || entry["projectPath"]
                            .as_str()
                            .is_some_and(|p| p == root_text);
                    let Some(path) = entry["installPath"].as_str().map(PathBuf::from) else {
                        continue;
                    };
                    if !applies || !is_bundle(&path) {
                        continue;
                    }
                    packages.push(json!({
                        "id": id, "scope": scope, "version": entry["version"],
                        // An update keeps `installedAt` from the first install and records
                        // when this version came in as `lastUpdated`.
                        "installedAt": entry["lastUpdated"].as_str().or(entry["installedAt"].as_str()),
                        "bundle": bundle(&path),
                    }));
                }
            }
        }
        Ok(None) => sources.push(looked(&record, false, None)),
        Err(error) => sources.push(looked(&record, true, Some(error))),
    }
    let mut layers = Vec::new();
    for (layer, path) in [
        ("user", config.join("settings.json")),
        ("project", root.join(".claude/settings.json")),
        ("local", root.join(".claude/settings.local.json")),
    ] {
        match documents::input(&path).map_err(|e| e.to_string()) {
            Ok(settings) => {
                sources.push(looked(&path, true, None));
                layers.push(json!({
                    "layer": layer, "path": path.to_string_lossy(),
                    "enabledPlugins": settings.get("enabledPlugins").cloned().unwrap_or(json!({})),
                    "commands": settings_commands(&settings),
                    "deny": permission(&settings, "deny"),
                    "ask": permission(&settings, "ask"),
                    "allow": permission(&settings, "allow"),
                    "disableAllHooks": settings["disableAllHooks"] == true,
                    "failClosed": fail_closed(&settings),
                }));
            }
            Err(_) if !path.exists() => sources.push(looked(&path, false, None)),
            Err(error) => sources.push(looked(&path, true, Some(error))),
        }
    }
    json!({
        "host": "claude", "installed": config.is_dir(), "config": config.to_string_lossy(),
        "packages": packages, "settings": layers, "sources": sources,
    })
}

/// `PreToolUse` → `pre_tool_use`, as Codex keys hook approvals.
fn snake(event: &str) -> String {
    let mut out = String::new();
    for (index, ch) in event.char_indices() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// The approval keys a Codex plugin's hooks file declares: `<event>:<group>:<hook>`.
fn declared_hooks(hooks: &Value) -> Vec<String> {
    let mut keys = Vec::new();
    for (event, groups) in hooks["hooks"].as_object().into_iter().flatten() {
        for (group, entry) in groups.as_array().into_iter().flatten().enumerate() {
            for index in 0..entry["hooks"].as_array().map_or(0, Vec::len) {
                keys.push(format!("{}:{group}:{index}", snake(event)));
            }
        }
    }
    keys
}

/// The dotted keys of a Codex `config.toml` with their values as text: `Ok(None)` when the
/// file is absent, an error text when it could not be read in full.
fn codex_keys(config_file: &Path) -> Result<Option<Map<String, Value>>, String> {
    let unread = || "config.toml could not be read in full".to_owned();
    match files::read_bounded(config_file, config::CONFIGURATION_BYTES) {
        Ok(bytes) => match config::extract("config.toml", &bytes) {
            Ok(extraction) if !extraction.partial => Ok(Some(
                extraction
                    .evidence
                    .into_iter()
                    .map(|evidence| (evidence.name, json!(evidence.target)))
                    .collect(),
            )),
            _ => Err(unread()),
        },
        Err(files::ReadError::Io(error)) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(unread()),
    }
}

/// How much of one plugin, in bytes and entries, a content fingerprint reads.
const PLUGIN_BYTES: u64 = 1024 * 1024 * 1024;
const PLUGIN_ENTRIES: usize = 20_000;

/// The fingerprint Codex binds a plugin's hook approvals to (`trusted_content_hash`), as
/// Codex 0.167 computes it (`hooks/src/engine/plugin_fingerprint.rs`): SHA-256 over a tag,
/// then every entry beneath the plugin root in sorted pre-order as its relative path
/// (length-prefixed), its kind and, for a file, its length and bytes. Python caches and
/// virtual environments are left out; any other kind of entry (a link) has no fingerprint.
pub fn codex_content_hash(root: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let skipped = |name: &std::ffi::OsStr| {
        let name = name.to_string_lossy();
        name == "__pycache__"
            || name == ".venv"
            || name.ends_with(".pyc")
            || name.ends_with(".egg-info")
    };
    let mut hash = Sha256::new();
    hash.update(b"codex-plugin-bundle-v1");
    let (mut stack, mut entries, mut bytes) = (vec![root.to_path_buf()], 0usize, 0u64);
    while let Some(path) = stack.pop() {
        entries += 1;
        if entries > PLUGIN_ENTRIES {
            return Err("plugin holds too many files to fingerprint".into());
        }
        let name = path
            .strip_prefix(root)
            .map_err(|_| "entry outside the plugin".to_owned())?
            .as_os_str()
            .as_encoded_bytes();
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name);
        let meta = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if meta.is_dir() {
            hash.update(b"directory");
            let mut children: Vec<PathBuf> = fs::read_dir(&path)
                .map_err(|error| error.to_string())?
                .filter_map(Result::ok)
                .filter(|entry| !skipped(&entry.file_name()))
                .map(|entry| entry.path())
                .collect();
            children.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
            stack.extend(children);
        } else if meta.is_file() {
            bytes += meta.len();
            if bytes > PLUGIN_BYTES {
                return Err("plugin is too large to fingerprint".into());
            }
            hash.update(b"file");
            hash.update(meta.len().to_le_bytes());
            let mut file = fs::File::open(&path)
                .map_err(|error| error.to_string())?
                .take(meta.len());
            let (mut copied, mut buffer) = (0u64, vec![0u8; 64 * 1024]);
            loop {
                let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
                if read == 0 {
                    break;
                }
                hash.update(&buffer[..read]);
                copied += read as u64;
            }
            if copied != meta.len() {
                return Err("plugin file changed while fingerprinting".into());
            }
        } else {
            return Err(format!(
                "{} is neither a file nor a folder",
                path.strip_prefix(root).unwrap_or(&path).display()
            ));
        }
    }
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("sha256:{digest}"))
}

/// Codex: configured Craft plugins and whether each is enabled, the project's trust level,
/// the hooks feature switch, recorded hook approvals against the hooks each installed bundle
/// declares and against its current content, and other hook files holding commands.
pub fn codex(root: &Path) -> Value {
    let Some(home) = variable("CODEX_HOME").or_else(|| home().map(|h| h.join(".codex"))) else {
        return json!({"host": "codex", "installed": false, "reason": "no home directory"});
    };
    let config_file = home.join("config.toml");
    let mut sources = Vec::new();
    let keys = match codex_keys(&config_file) {
        Ok(Some(keys)) => {
            sources.push(looked(&config_file, true, None));
            keys
        }
        Ok(None) => {
            sources.push(looked(&config_file, false, None));
            Map::new()
        }
        Err(error) => {
            sources.push(looked(&config_file, true, Some(error)));
            Map::new()
        }
    };
    let root_text = root.to_string_lossy();
    let trust = keys
        .get(&format!("projects.{root_text}.trust_level"))
        .cloned()
        .unwrap_or(Value::Null);
    let hooks_feature = keys
        .get("features.hooks")
        .or_else(|| keys.get("features.codex_hooks"))
        .cloned()
        .unwrap_or(Value::Null);
    let approved: Vec<&str> = keys
        .keys()
        .filter_map(|key| {
            key.strip_prefix("hooks.state.")?
                .strip_suffix(".trusted_hash")
        })
        .collect();
    let mut packages = Vec::new();
    let cache = home.join("plugins/cache");
    for marketplace in fs::read_dir(&cache).into_iter().flatten().flatten() {
        for package in fs::read_dir(marketplace.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            for version in fs::read_dir(package.path()).into_iter().flatten().flatten() {
                let path = version.path();
                if !is_bundle(&path) {
                    continue;
                }
                let id = format!(
                    "{}@{}",
                    package.file_name().to_string_lossy(),
                    marketplace.file_name().to_string_lossy()
                );
                let declared = json_file(&path.join("platform-hooks/hooks.json"))
                    .ok()
                    .flatten()
                    .map(|hooks| declared_hooks(&hooks))
                    .unwrap_or_default();
                let prefix = format!("{id}:platform-hooks/hooks.json:");
                let unapproved = declared
                    .iter()
                    .filter(|key| !approved.contains(&format!("{prefix}{key}").as_str()))
                    .count();
                // The plugin content each approval was given to, where Codex recorded one.
                let recorded: Vec<&Value> = declared
                    .iter()
                    .filter_map(|key| {
                        keys.get(&format!("hooks.state.{prefix}{key}.trusted_content_hash"))
                    })
                    .collect();
                let (stale, content) = if recorded.is_empty() {
                    (0, json!("not-recorded"))
                } else {
                    match codex_content_hash(&path) {
                        Ok(current) => {
                            let stale = recorded.iter().filter(|r| ***r != json!(current)).count();
                            (stale, json!(if stale == 0 { "match" } else { "changed" }))
                        }
                        Err(error) => (0, json!({"error": error})),
                    }
                };
                packages.push(json!({
                    "id": id, "version": version.file_name().to_string_lossy(),
                    "enabled": keys.get(&format!("plugins.{id}.enabled")).cloned().unwrap_or(Value::Null),
                    "hooks": declared.len(), "unapproved": unapproved,
                    "staleApprovals": stale, "approvedContent": content,
                    "bundle": bundle(&path), "installedMs": installed_ms(&path),
                }));
            }
        }
    }
    // Craft plugins the configuration names, installed or not.
    let configured: Vec<Value> = keys
        .iter()
        .filter_map(|(key, enabled)| {
            let id = key.strip_prefix("plugins.")?.strip_suffix(".enabled")?;
            id.starts_with("craft-")
                .then(|| json!({"id": id, "enabled": enabled}))
        })
        .collect();
    let mut commands = Vec::new();
    let mut closed = Vec::new();
    for path in [home.join("hooks.json"), root.join(".codex/hooks.json")] {
        match json_file(&path) {
            Ok(Some(hooks)) => {
                sources.push(looked(&path, true, None));
                closed.extend(
                    fail_closed(&hooks)
                        .into_iter()
                        .map(|c| json!({"path": path.to_string_lossy(), "command": c})),
                );
                commands.extend(
                    settings_commands(&hooks)
                        .into_iter()
                        .map(|c| json!({"path": path.to_string_lossy(), "command": c})),
                );
            }
            Ok(None) => sources.push(looked(&path, false, None)),
            Err(error) => sources.push(looked(&path, true, Some(error))),
        }
    }
    // Paths a permission profile keeps commands from reading or writing, as the keys name them.
    let denied: Vec<&str> = keys
        .iter()
        .filter(|(key, access)| key.starts_with("permissions.") && **access == json!("deny"))
        .map(|(key, _)| key.as_str())
        .collect();
    json!({
        "host": "codex", "installed": home.is_dir(), "config": home.to_string_lossy(),
        "trust": trust, "hooksFeature": hooks_feature, "packages": packages,
        "configured": configured, "commands": commands, "failClosed": closed, "sources": sources,
        "defaultPermissions": keys.get("default_permissions").cloned().unwrap_or(Value::Null),
        "denied": denied,
    })
}

/// How much of a `.cursorignore` is read.
const IGNORE_BYTES: usize = 256 * 1024;

/// The lines of the project's `.cursorignore` that take `.env` files back out of what Cursor
/// ignores by default (`!.env`, `!**/.env.local`). Empty without the file or such a line.
pub fn cursor_reincluded(root: &Path) -> Vec<String> {
    let Ok(bytes) = files::read_bounded(&root.join(".cursorignore"), IGNORE_BYTES) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('!') && line.contains(".env"))
        .map(str::to_owned)
        .collect()
}

/// How many Codex session records, and how much of each, a session listing reads.
const SESSION_FILES: usize = 64;
const SESSION_HEAD: usize = 256 * 1024;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Codex sessions that ran at least one turn in a directory within `root` and started after
/// `since_ms`, as `(session id, start in ms)`, from Codex's own records
/// (`sessions/YYYY/MM/DD/rollout-*.jsonl`: a `session_meta` line, then `task_started` once a
/// turn runs). Folders are named in local time, so a day before `since_ms` is read too; the
/// newest records are read first, at most [`SESSION_FILES`]. Nothing else of a session is
/// returned.
pub fn codex_sessions(root: &Path, since_ms: i64) -> Vec<(String, i64)> {
    let Some(home) = variable("CODEX_HOME").or_else(|| home().map(|h| h.join(".codex"))) else {
        return Vec::new();
    };
    let first_day = craft_engine::timestamp::format(since_ms.saturating_sub(DAY_MS));
    let first_day = first_day.get(..10).unwrap_or_default();
    let named = |path: &Path| -> Vec<(String, PathBuf)> {
        let mut found: Vec<(String, PathBuf)> = fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path(),
                )
            })
            .collect();
        found.sort();
        found.reverse();
        found
    };
    let mut records = Vec::new();
    'days: for (year, year_path) in named(&home.join("sessions")) {
        for (month, month_path) in named(&year_path) {
            for (day, day_path) in named(&month_path) {
                if format!("{year}-{month}-{day}").as_str() < first_day {
                    break 'days;
                }
                for (name, path) in named(&day_path) {
                    if name.starts_with("rollout-") && name.ends_with(".jsonl") {
                        records.push(path);
                        if records.len() == SESSION_FILES {
                            break 'days;
                        }
                    }
                }
            }
        }
    }
    let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut sessions = Vec::new();
    for path in records {
        let Ok(head) = files::read_head(&path, SESSION_HEAD) else {
            continue;
        };
        let mut lines = head.split(|byte| *byte == b'\n');
        let Some(meta) = lines
            .next()
            .and_then(|line| serde_json::from_slice::<Value>(line).ok())
        else {
            continue;
        };
        let meta = &meta["payload"];
        let (Some(id), Some(started), Some(cwd)) = (
            meta["id"].as_str(),
            meta["timestamp"]
                .as_str()
                .and_then(craft_engine::timestamp::parse),
            meta["cwd"].as_str(),
        ) else {
            continue;
        };
        let cwd = fs::canonicalize(cwd).unwrap_or_else(|_| PathBuf::from(cwd));
        let turned = lines.any(|line| {
            line.windows(TURN.len()).any(|window| window == TURN)
                && serde_json::from_slice::<Value>(line)
                    .is_ok_and(|event| event["payload"]["type"] == "task_started")
        });
        if started > since_ms && turned && cwd.starts_with(&root) {
            sessions.push((id.to_owned(), started));
        }
    }
    sessions
}

/// The event type Codex records when a turn starts.
const TURN: &[u8] = b"\"task_started\"";

/// When the bundle at `path` was installed, in ms: the later of its plugin manifest's and its
/// folder's modification times. Codex makes the folder at the install, but copies the files
/// with the times they had in the marketplace, which can be days earlier.
pub fn installed_ms(path: &Path) -> Option<i64> {
    let modified = |path: &Path| fs::metadata(path).and_then(|meta| meta.modified()).ok();
    let manifest = [".codex-plugin/plugin.json", ".claude-plugin/plugin.json"]
        .iter()
        .find_map(|manifest| modified(&path.join(manifest)));
    let time = manifest.max(modified(path))?;
    let elapsed = time.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(elapsed.as_millis()).ok()
}

/// Whether a host setting turns the plugin `id` off for `project`. Claude Code: the last of
/// the user, project and local settings naming it says `false`. Codex: its configuration
/// was read and does not enable it. Other hosts load every package an overlay ships.
fn turned_off(host: &str, project: &Path, id: &str) -> bool {
    match host {
        "claude" => {
            let Some(config) =
                variable("CLAUDE_CONFIG_DIR").or_else(|| home().map(|h| h.join(".claude")))
            else {
                return false;
            };
            [
                config.join("settings.json"),
                project.join(".claude/settings.json"),
                project.join(".claude/settings.local.json"),
            ]
            .iter()
            .rev()
            .find_map(|path| {
                documents::input(path)
                    .ok()?
                    .get("enabledPlugins")?
                    .get(id)
                    .cloned()
            })
            .is_some_and(|enabled| enabled != true)
        }
        "codex" => variable("CODEX_HOME")
            .or_else(|| home().map(|h| h.join(".codex")))
            .and_then(|home| codex_keys(&home.join("config.toml")).ok().flatten())
            .is_some_and(|keys| keys.get(&format!("plugins.{id}.enabled")) != Some(&json!("true"))),
        _ => false,
    }
}

/// The Craft packages `host` has installed beside the running `bundle` of `package`, by
/// name, or `None` when the bundle sits in no layout a host installs. A plugin cache keeps
/// `<marketplace>/<package>/<version>`; an overlay or a marketplace checkout keeps `<package>`
/// folders side by side. The running package always counts: its hook ran.
pub fn packages(host: &str, project: &Path, bundle: &Path, package: &str) -> Option<Vec<String>> {
    if !is_bundle(bundle) {
        return None;
    }
    let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned());
    let folders = |path: &Path| -> Vec<PathBuf> {
        fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect()
    };
    let parent = bundle.parent()?;
    let mut found = vec![package.to_owned()];
    if name(bundle).as_deref() == Some(package) {
        found.extend(
            folders(parent)
                .iter()
                .filter(|sibling| is_bundle(sibling))
                .filter_map(|sibling| name(sibling)),
        );
    } else if name(parent).as_deref() == Some(package) {
        let market = parent.parent()?;
        let marketplace = name(market)?;
        for sibling in folders(market) {
            let Some(sibling_name) = name(&sibling) else {
                continue;
            };
            if folders(&sibling).iter().any(|version| is_bundle(version))
                && !turned_off(host, project, &format!("{sibling_name}@{marketplace}"))
            {
                found.push(sibling_name);
            }
        }
    } else {
        return None;
    }
    found.sort();
    found.dedup();
    Some(found)
}

/// The package a bundle carries, by the name in its manifest.
fn bundle_package(bundle: &Path) -> Option<String> {
    ["source-capability.json", "capability.json"]
        .iter()
        .find_map(|manifest| json_file(&bundle.join(manifest)).ok().flatten())
        .and_then(|manifest| manifest["name"].as_str().map(str::to_owned))
}

/// The roots of the Craft packages installed beside the running `bundle`, itself first, or
/// `None` when it sits in no layout a host installs. Side by side, each sibling folder that is
/// a bundle; in a plugin cache (`<marketplace>/<package>/<version>`), each other package's
/// folder of the same version, else its only version. A package with several other versions
/// is left out rather than guessed.
pub fn package_roots(bundle: &Path) -> Option<Vec<PathBuf>> {
    if !is_bundle(bundle) {
        return None;
    }
    let package = bundle_package(bundle)?;
    let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned());
    let folders = |path: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        found.sort();
        found
    };
    let parent = bundle.parent()?;
    let mut roots = vec![bundle.to_path_buf()];
    if name(bundle).as_deref() == Some(&package) {
        roots.extend(
            folders(parent)
                .into_iter()
                .filter(|sibling| sibling != bundle && is_bundle(sibling)),
        );
    } else if name(parent).as_deref() == Some(&package) {
        let version = name(bundle);
        for sibling in folders(parent.parent()?)
            .into_iter()
            .filter(|s| s != parent)
        {
            let versions: Vec<PathBuf> = folders(&sibling)
                .into_iter()
                .filter(|v| is_bundle(v))
                .collect();
            let same = versions.iter().find(|v| name(v) == version);
            let only = (versions.len() == 1).then(|| &versions[0]);
            roots.extend(same.or(only).cloned());
        }
    } else {
        return None;
    }
    Some(roots)
}

/// A project overlay a host loads from the repository, with the bundle each of its commands
/// starts from (commands run from the project root): `{host, path, present, commands, bundles}`.
pub fn overlay(host: &str, root: &Path, relative: &str) -> Value {
    let path = &root.join(relative);
    match json_file(path) {
        Ok(Some(found)) => {
            // Cursor and Copilot overlays list commands per event without a `hooks` group.
            let mut commands = settings_commands(&found);
            for events in found["hooks"].as_object().into_iter() {
                for entry in events.values().filter_map(Value::as_array).flatten() {
                    for key in ["command", "bash"] {
                        if let Some(command) = entry[key].as_str() {
                            commands.push(command.to_owned());
                        }
                    }
                }
            }
            // Each command starts from its package root: `r="./packages/<name>"`.
            let mut roots: Vec<String> = commands
                .iter()
                .filter_map(|c| {
                    c.strip_prefix("r=\"")?
                        .split_once('"')
                        .map(|(r, _)| r.to_owned())
                })
                .filter(|r| !r.contains('$'))
                .collect();
            roots.sort();
            roots.dedup();
            let bundles: Vec<Value> = roots.iter().map(|r| bundle(&root.join(r))).collect();
            json!({"host": host, "path": path.to_string_lossy(), "present": true, "commands": commands, "bundles": bundles,
                "failClosed": fail_closed(&found), "disableAllHooks": found["disableAllHooks"] == true})
        }
        Ok(None) => {
            json!({"host": host, "path": path.to_string_lossy(), "present": false, "commands": []})
        }
        Err(error) => {
            json!({"host": host, "path": path.to_string_lossy(), "present": true, "error": error, "commands": []})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_that_kept_its_files_times_is_dated_by_its_folder() {
        let base = std::env::temp_dir().join(format!("craft-installed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let manifest = base.join(".codex-plugin/plugin.json");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(&manifest, "{}").unwrap();
        let day = std::time::Duration::from_secs(86_400);
        let released = std::time::SystemTime::now() - 12 * day;
        let file = fs::File::options().write(true).open(&manifest).unwrap();
        file.set_modified(released).unwrap();
        let recent = std::time::SystemTime::now() - day;
        let recent = recent.duration_since(std::time::UNIX_EPOCH).unwrap();
        assert!(installed_ms(&base).unwrap() > recent.as_millis() as i64);
        fs::remove_dir_all(&base).unwrap();
        assert_eq!(installed_ms(&base), None);
    }

    #[test]
    fn a_bundle_names_its_launcher_including_one_an_earlier_release_put_in_bin() {
        let base = std::env::temp_dir().join(format!("craft-launcher-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (current, earlier) = if cfg!(windows) {
            ("support/craft.cmd", "bin/craft.cmd")
        } else {
            ("support/craft", "bin/craft")
        };
        fs::create_dir_all(base.join("support")).unwrap();
        fs::create_dir_all(base.join("bin")).unwrap();
        let found = bundle(&base);
        assert_eq!(found["launcher"], false);
        assert!(found.get("launcherPath").is_none());
        fs::write(base.join(earlier), "").unwrap();
        let found = bundle(&base);
        assert_eq!(found["launcher"], true);
        assert_eq!(found["launcherPath"], earlier);
        // Both present, as a current release installed over an earlier one: the current wins.
        fs::write(base.join(current), "").unwrap();
        assert_eq!(bundle(&base)["launcherPath"], current);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn codex_approval_keys_follow_event_group_and_hook_order() {
        let hooks = json!({"hooks": {
            "PreToolUse": [{"hooks": [{"command": "a"}]}],
            "SessionStart": [{"hooks": [{"command": "b"}]}, {"hooks": [{"command": "c"}, {"command": "d"}]}]
        }});
        assert_eq!(
            declared_hooks(&hooks),
            [
                "pre_tool_use:0:0",
                "session_start:0:0",
                "session_start:1:0",
                "session_start:1:1"
            ]
        );
    }

    #[test]
    fn a_permission_profile_is_read_with_the_paths_it_denies() {
        let file =
            std::env::temp_dir().join(format!("craft-codex-keys-{}.toml", std::process::id()));
        fs::write(
            &file,
            "default_permissions = \"project-edit\"\n\n[permissions.project-edit.filesystem]\n\":minimal\" = \"read\"\n\"~/Documents\" = \"deny\"\n\n[permissions.project-edit.filesystem.\":workspace_roots\"]\n\".\" = \"write\"\n\"**/*.env\" = \"deny\"\n",
        )
        .unwrap();
        let keys = codex_keys(&file).unwrap().unwrap();
        let _ = fs::remove_file(&file);
        assert_eq!(keys["default_permissions"], "project-edit");
        let workspace = "permissions.project-edit.filesystem.:workspace_roots.";
        assert_eq!(keys[&format!("{workspace}**/*.env")], "deny");
        assert_eq!(keys[&format!("{workspace}.")], "write");
        assert_eq!(
            keys["permissions.project-edit.filesystem.~/Documents"],
            "deny"
        );
    }

    /// The value Codex 0.167 records as `trusted_content_hash` for this tree (reference
    /// computed from its published algorithm, which reproduced recorded approvals of real
    /// plugins). Windows names nested entries with its own separator, so the value differs.
    #[cfg(unix)]
    #[test]
    fn a_plugin_fingerprint_is_the_one_codex_records_with_an_approval() {
        let root = std::env::temp_dir().join(format!("craft-fingerprint-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for dir in ["sub", "__pycache__", ".hidden"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for (file, text) in [
            ("a.txt", "a\n"),
            ("sub/b.txt", "b"),
            ("__pycache__/x.pyc", "x"),
            (".hidden/h", "h"),
            ("old.pyc", "c"),
        ] {
            fs::write(root.join(file), text).unwrap();
        }
        let hash = codex_content_hash(&root).unwrap();
        assert_eq!(
            hash,
            "sha256:b014e4cd12eab7da9958c554a4fa4598ef7cf02c688144df52c8f3cae5583766"
        );
        // Any file of the plugin is part of it; a cache is not; a link has no fingerprint.
        fs::write(root.join("__pycache__/y.pyc"), "y").unwrap();
        assert_eq!(codex_content_hash(&root).unwrap(), hash);
        fs::write(root.join(".hidden/h"), "changed").unwrap();
        assert_ne!(codex_content_hash(&root).unwrap(), hash);
        std::os::unix::fs::symlink(root.join("a.txt"), root.join("link")).unwrap();
        let error = codex_content_hash(&root).unwrap_err();
        assert_eq!(error, "link is neither a file nor a folder");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn installed_package_roots_are_found_beside_the_running_bundle() {
        let base = std::env::temp_dir().join(format!("craft-roots-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let package = |path: &Path, name: &str| {
            fs::create_dir_all(path.join("support/native-bin")).unwrap();
            fs::write(path.join("support/native-bin/runtime.json"), "{}").unwrap();
            fs::write(
                path.join("source-capability.json"),
                format!("{{\"name\":\"{name}\"}}"),
            )
            .unwrap();
        };
        // Side by side: a marketplace checkout or an export's plugins folder.
        let plugins = base.join("export/plugins");
        for name in ["craft-delivery", "craft-engineering"] {
            package(&plugins.join(name), name);
        }
        fs::create_dir_all(plugins.join("notes")).unwrap();
        let delivery = plugins.join("craft-delivery");
        assert_eq!(
            package_roots(&delivery).unwrap(),
            [delivery.clone(), plugins.join("craft-engineering")]
        );
        // A plugin cache: the same version of each other package, else its only version;
        // several other versions are not guessed.
        let cache = base.join("cache/market");
        package(&cache.join("craft-delivery/0.0.8"), "craft-delivery");
        package(&cache.join("craft-delivery/0.0.7"), "craft-delivery");
        package(&cache.join("craft-engineering/0.0.7"), "craft-engineering");
        package(&cache.join("craft-engineering/0.0.8"), "craft-engineering");
        package(&cache.join("craft-review/0.0.6"), "craft-review");
        package(&cache.join("craft-stories/0.0.5"), "craft-stories");
        package(&cache.join("craft-stories/0.0.6"), "craft-stories");
        let running = cache.join("craft-delivery/0.0.8");
        assert_eq!(
            package_roots(&running).unwrap(),
            [
                running.clone(),
                cache.join("craft-engineering/0.0.8"),
                cache.join("craft-review/0.0.6")
            ]
        );
        // Not a bundle, or in no host layout.
        assert!(package_roots(&base.join("export")).is_none());
        let loose = base.join("loose/elsewhere");
        package(&loose, "craft-delivery");
        assert!(package_roots(&loose).is_none());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn hook_commands_are_read_from_claude_shaped_settings() {
        let settings = json!({"hooks": {"PostToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "x hook claude after-tool"}]}]}});
        assert_eq!(settings_commands(&settings), ["x hook claude after-tool"]);
        assert!(settings_commands(&json!({})).is_empty());
    }
}
