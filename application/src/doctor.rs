//! `craft doctor`: observe how each host installed Craft for this project and report, from
//! files only, whether its hooks would run. Read-only unless asked: `--deny-secret-files`
//! merges Claude's secret-file deny rules into the project's local Claude settings, and
//! `--fail-closed` makes Craft's safety hook stop the tool call when it fails, where the host
//! has a switch. No host is started. Each configured code host or tracker is read once with
//! its CLI, a read only, unless `--offline` is given.
use crate::failure::Failure;
use craft_engine::services::check;
use craft_platform::{host_hooks, host_install, host_settings, process, state, telemetry};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// Repository overlays the exports install, by host.
const OVERLAYS: [(&str, &str); 3] = [
    ("cursor", ".cursor/hooks.json"),
    ("copilot", ".github/hooks/craft-capabilities.json"),
    ("gemini", ".gemini/settings.json"),
];

/// The latest `host.hook` event per host and package in the retained telemetry, with the
/// retained window; `local: false` when the project turned telemetry off.
fn hook_events(root: &Path) -> Value {
    let effective = crate::telemetry::effective(root);
    let Ok((records, storage)) = telemetry::snapshot(root) else {
        return json!({"local": effective["local"], "lastSeen": [], "readable": false});
    };
    let mut latest: Vec<Value> = Vec::new();
    // Hook runs that gave no answer, per host and package: input not read, or a failure.
    let mut unanswered: Vec<Value> = Vec::new();
    let mut first: Option<&str> = None;
    // The last resume state each host session reached after a compaction.
    let mut resumes: Vec<Value> = Vec::new();
    for record in &records {
        let at = record["timestamp"].as_str().unwrap_or_default();
        if first.is_none_or(|f| at < f) && !at.is_empty() {
            first = Some(at);
        }
        if record["name"] != "host.hook" {
            continue;
        }
        if let Some(state) = record["attributes"]["restore"].as_str() {
            let row = json!({"host": record["host"], "session": record["sessionId"], "state": state,
                "lifecycle": record["attributes"]["lifecycle"], "at": at});
            match resumes
                .iter_mut()
                .find(|seen| seen["host"] == row["host"] && seen["session"] == row["session"])
            {
                Some(seen) if seen["at"].as_str().unwrap_or_default() <= at => *seen = row,
                Some(_) => {}
                None => resumes.push(row),
            }
        }
        let status = record["attributes"]["inputStatus"]
            .as_str()
            .unwrap_or("complete");
        let unread = status != "complete";
        if unread || record["outcome"] == "failure" {
            let key = (&record["host"], &record["attributes"]["package"]);
            let index = unanswered
                .iter()
                .position(|row| (&row["host"], &row["package"]) == key)
                .unwrap_or_else(|| {
                    unanswered
                        .push(json!({"host": key.0, "package": key.1, "unread": 0, "failed": 0}));
                    unanswered.len() - 1
                });
            let row = &mut unanswered[index];
            let field = if unread { "unread" } else { "failed" };
            row[field] = json!(row[field].as_u64().unwrap_or(0) + 1);
            if row["at"].as_str().is_none_or(|seen| seen < at) {
                row["at"] = json!(at);
                row["lifecycle"] = record["attributes"]["lifecycle"].clone();
            }
        }
        let row = json!({
            "host": record["host"], "package": record["attributes"]["package"],
            "lifecycle": record["attributes"]["lifecycle"], "packVersion": record["packVersion"],
            "at": at, "outcome": record["outcome"],
        });
        match latest
            .iter_mut()
            .find(|seen| seen["host"] == row["host"] && seen["package"] == row["package"])
        {
            Some(seen) if seen["at"].as_str().unwrap_or_default() < at => *seen = row,
            Some(_) => {}
            None => latest.push(row),
        }
    }
    // Every installed package's hook sees the same event: a host's count is its package's
    // that saw the most.
    let mut per_host: Vec<Value> = Vec::new();
    for row in unanswered {
        let total =
            |row: &Value| row["unread"].as_u64().unwrap_or(0) + row["failed"].as_u64().unwrap_or(0);
        match per_host.iter_mut().find(|seen| seen["host"] == row["host"]) {
            Some(seen) if total(seen) < total(&row) => *seen = row,
            Some(_) => {}
            None => per_host.push(row),
        }
    }
    json!({"local": effective["local"], "window": {"first": first}, "lastSeen": latest, "unanswered": per_host,
        "resumes": craft_engine::doctor::resumes(&resumes), "retained": retained(root, storage.bytes)})
}

/// What the local telemetry keeps on disk: the rolling log and the session summaries.
fn retained(root: &Path, log_bytes: u64) -> Value {
    use craft_engine::telemetry::summary;
    let policy = telemetry::policy(root);
    let summaries = match telemetry::summaries(root) {
        Ok(None) => summary::retained(&summary::empty(), 0, policy),
        Ok(Some((mut state, bytes))) => {
            craft_engine::values::normalize_numbers(&mut state);
            match summary::validate(&state) {
                Ok(()) => summary::retained(&state, bytes, policy),
                Err(error) => json!({"error": error, "bytes": bytes}),
            }
        }
        Err(error) => json!({"error": error.to_string()}),
    };
    json!({"logBytes": log_bytes, "logMaxBytes": 2 * telemetry::MAX_BYTES, "summaries": summaries})
}

/// The launcher a status-line command runs when it is Craft's own (`'<launcher>' statusline
/// claude …`, as `host-setup` writes it); `None` for any other command.
fn craft_launcher(command: &str) -> Option<&str> {
    if !command.contains(" statusline claude ") {
        return None;
    }
    match command.strip_prefix('\'') {
        Some(rest) => rest.split('\'').next(),
        None => command.split_whitespace().next(),
    }
}

/// The effective Claude status line: whether one is set, where, and when it runs Craft,
/// whether that launcher exists and which Craft version its bundle carries.
fn status_line(root: &Path) -> Value {
    let found = match host_settings::inspect(root) {
        Ok(found) => found,
        Err(error) => return json!({"error": error.to_string()}),
    };
    let mut out = json!({"configured": !found["statusLine"].is_null(), "source": found["source"]});
    let Some(launcher) = found["statusLine"]["command"]
        .as_str()
        .and_then(craft_launcher)
    else {
        return out;
    };
    out["launcher"] = json!(launcher);
    // Exactly as `host-setup` writes it, so setup may replace it.
    out["own"] = json!(crate::setup::own_display(&found["statusLine"]).is_some());
    // A stable launcher runs the package launcher it names.
    let stable = craft_platform::host_launcher::target(Path::new(launcher));
    if let Some(runs) = &stable {
        out["stable"] = json!(true);
        out["runs"] = json!(runs);
    }
    let launcher = stable.unwrap_or_else(|| launcher.into());
    // `<bundle>/support/craft` or `craft.cmd`: the bundle's runtime manifest names its version.
    let bundle = state::physical(&launcher)
        .ok()
        .and_then(|path| path.parent()?.parent().map(Path::to_path_buf));
    out["present"] = json!(bundle.is_some());
    if let Some(bundle) = bundle {
        out["packVersion"] = host_install::bundle(&bundle)["packVersion"].clone();
    }
    out
}

/// Adds to each package of `packages` what its installed files are beside its build's digests.
fn compare_files(packages: &mut Value, bundle: fn(&mut Value) -> &mut Value) {
    for package in packages.as_array_mut().into_iter().flatten() {
        let bundle = bundle(package);
        if let Some(path) = bundle["path"].as_str().map(str::to_owned) {
            bundle["files"] = host_install::package_files(Path::new(&path));
        }
    }
}

/// Each host's own shell-command rules, `{claude|codex|gemini: {rules, notLoaded, unread}}`, every
/// rule beside the decision Craft's policy gives the command it names. A file's text is only
/// parsed here; the report keeps the rules, not the files.
fn command_rules(root: &Path, claude: &Value, codex_trusted: bool) -> Value {
    use craft_engine::doctor::host_rules;
    let settings = crate::project::settings(root, None).ok();
    let roots = [root.to_string_lossy().into_owned()];
    let place = craft_engine::safety::Place {
        roots: &roots,
        cwd: &roots[0],
        temp: &[],
    };
    let beside = |mut rule: Value, source: &str| {
        rule["source"] = json!(source);
        rule["craft"] = match (rule["probe"].as_str(), settings.as_ref()) {
            (Some(probe), Some(settings)) => {
                craft_engine::safety::decision(settings, &place, probe)
            }
            _ => Value::Null,
        };
        if let Some(craft) = rule["craft"].as_object_mut() {
            craft.retain(|key, _| matches!(key.as_str(), "decision" | "outcome" | "rule"));
        }
        rule
    };
    let mut found = json!({
        "claude": {"rules": [], "notLoaded": [], "unread": []},
        "codex": {"rules": [], "notLoaded": [], "unread": []},
        "gemini": {"rules": [], "notLoaded": [], "unread": []},
    });
    for layer in claude["settings"].as_array().into_iter().flatten() {
        let name = layer["layer"].as_str().unwrap_or("?");
        for outcome in ["deny", "ask", "allow"] {
            for entry in layer[outcome].as_array().into_iter().flatten() {
                if let Some(rule) = entry.as_str().and_then(|e| host_rules::claude(e, outcome)) {
                    add(&mut found, "claude", "rules", beside(rule, name));
                }
            }
        }
    }
    for file in host_install::command_rule_files(root, codex_trusted) {
        let host = file["host"].as_str().unwrap_or_default().to_owned();
        let path = file["path"].as_str().unwrap_or("?");
        if file["loaded"] != true {
            add(&mut found, &host, "notLoaded", json!(path));
            continue;
        }
        let Some(text) = file["text"].as_str() else {
            add(&mut found, &host, "unread", json!(path));
            continue;
        };
        // `user default.rules`: the layer and the file, the full path stays in `--json` sources.
        let source = format!(
            "{} {}",
            file["layer"].as_str().unwrap_or("?"),
            Path::new(path)
                .file_name()
                .map_or(path.into(), |n| n.to_string_lossy()),
        );
        let rules = match host.as_str() {
            "codex" => host_rules::codex(text),
            _ => host_rules::gemini(text),
        };
        for rule in rules {
            add(&mut found, &host, "rules", beside(rule, &source));
        }
    }
    found
}

/// Appends `value` to `found[host][list]`.
fn add(found: &mut Value, host: &str, list: &str, value: Value) {
    if let Some(entries) = found[host][list].as_array_mut() {
        entries.push(value);
    }
}

/// What doctor writes, each only on the consumer's explicit request.
pub struct Writes {
    pub deny_secret_files: bool,
    pub fail_closed: bool,
}

/// Output kept from one check read: enough for its first error line.
const CHECK_OUTPUT: usize = 4096;

/// How long a check read may take; `CRAFT_SERVICE_CHECK_TIMEOUT_MS` shortens it for tests.
fn check_timeout(planned: &Value) -> Duration {
    std::env::var("CRAFT_SERVICE_CHECK_TIMEOUT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or_else(|| {
            Duration::from_secs(
                planned["timeoutSeconds"]
                    .as_u64()
                    .unwrap_or(check::TIMEOUT_SECONDS),
            )
        })
}

/// Run one check read and say what it found.
fn run_check(root: &Path, planned: &Value) -> Value {
    let args: Vec<String> = planned["args"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|arg| arg.as_str().map(str::to_owned))
        .collect();
    let done = process::run_bounded(
        planned["command"].as_str().unwrap_or_default(),
        &args,
        root,
        check_timeout(planned),
        CHECK_OUTPUT,
    );
    let facts = json!({
        "started": done.started,
        "exit": done.exit,
        "timedOut": done.timed_out,
        "output": String::from_utf8_lossy(&done.output),
        "error": done.error,
    });
    check::outcome(planned, &facts)
}

/// Each configured code host or tracker binding with what its check read found. With `live`
/// false nothing starts; distinct reads run side by side, and a read two services share once.
fn service_checks(root: &Path, settings: &Value, live: bool) -> Value {
    let mut checks = check::plan(settings);
    let key = |planned: &Value| json!([planned["command"], planned["args"]]);
    let mut reads: Vec<(Value, &Value)> = Vec::new();
    for planned in &checks {
        if live && planned.get("code").is_none() && !reads.iter().any(|(k, _)| *k == key(planned)) {
            reads.push((key(planned), planned));
        }
    }
    let found: Vec<(Value, Value)> = std::thread::scope(|scope| {
        let running: Vec<_> = reads
            .into_iter()
            .map(|(k, planned)| (k, scope.spawn(move || run_check(root, planned))))
            .collect();
        running
            .into_iter()
            .map(|(k, read)| (k, read.join().unwrap_or_else(|_| json!({"code": "failed", "status": "problem", "detail": "the check read stopped"}))))
            .collect()
    });
    for planned in &mut checks {
        if planned.get("code").is_some() {
            continue;
        }
        if !live {
            planned["code"] = json!("not-checked");
            planned["reason"] = json!("--offline: no live read");
            continue;
        }
        let k = key(planned);
        if let (Some(entry), Some((_, outcome))) = (
            planned.as_object_mut(),
            found.iter().find(|(seen, _)| *seen == k),
        ) && let Some(outcome) = outcome.as_object()
        {
            entry.extend(outcome.clone());
        }
    }
    json!(checks)
}

/// Whether the bundle at `path` has a launcher that fails a before-tool hook it cannot run
/// when told to: one from a release that reads [`host_hooks::CLOSED`]. An earlier launcher,
/// or one still at `bin/craft`, would let the call through.
fn fails_closed_launcher(path: &str) -> bool {
    craft_platform::files::read_bounded(&Path::new(path).join("support/craft"), 65_536)
        .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains("CRAFT_HOOK_FAILURE"))
}

/// Whether the bundle at `path` has Craft's hook before a command a loading skill runs, which an
/// earlier runtime does not know and would fail.
fn judges_skill_commands(path: &str) -> bool {
    craft_platform::files::read_bounded(&Path::new(path).join("support/craft"), 65_536)
        .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains("before-skill-command"))
}

/// The Craft package whose installed bundle runs the fail-closed hook: `craft-delivery` when
/// installed, otherwise the first Craft package, as `(package, bundle path)`. Only a bundle
/// whose `support/craft` launcher can fail closed qualifies.
fn safety_bundle(packages: &Value) -> Option<(String, String)> {
    let found: Vec<(&str, &str)> = packages
        .as_array()
        .into_iter()
        .flatten()
        .filter(|package| package["bundle"]["launcher"] == true)
        .filter(|package| package["enabled"].as_str().is_none_or(|e| e == "true"))
        .filter_map(|package| {
            let name = package["id"].as_str()?.split('@').next()?;
            Some((name, package["bundle"]["path"].as_str()?))
        })
        .filter(|(name, path)| name.starts_with("craft-") && fails_closed_launcher(path))
        .collect();
    found
        .iter()
        .find(|(name, _)| *name == "craft-delivery")
        .or(found.first())
        .map(|(name, path)| (name.to_string(), path.to_string()))
}

/// `'text'` for a POSIX shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The fail-closed hook for `host` at `lifecycle`: its `sh` command and, for Codex, the PowerShell
/// command it runs on Windows. It runs the bundle's launcher, which fails rather than lets the
/// call through when the runtime cannot answer, so the host stops the call.
fn closed_hook(host: &str, lifecycle: &str, package: &str, bundle: &str) -> (String, String) {
    let args = format!("hook {host} {lifecycle} --package {package} --handler observe --scope any");
    let launcher = Path::new(bundle).join("support/craft");
    let windows = Path::new(bundle).join("support").join("craft.cmd");
    (
        format!(
            "{} {} {args}",
            host_hooks::CLOSED,
            quoted(&launcher.to_string_lossy())
        ),
        format!(
            "$env:CRAFT_HOOK_FAILURE='closed'; & '{}' {args}",
            windows.to_string_lossy().replace('\'', "''")
        ),
    )
}

/// The launcher a fail-closed command runs, when it names one: the quoted path after
/// [`host_hooks::CLOSED`].
fn closed_launcher(command: &str) -> Option<String> {
    let rest = command.split_once(host_hooks::CLOSED)?.1.trim_start();
    let rest = rest.strip_prefix('\'')?;
    Some(rest.split('\'').next()?.to_owned())
}

/// Craft's fail-closed before-tool hooks found for each host, each with whether the launcher it
/// names is still there (a hook naming none, as Cursor's project-relative one, counts as there).
fn fail_closed_facts(claude: &Value, codex: &Value, overlays: &[Value]) -> Value {
    let present = |command: &str| {
        closed_launcher(command).is_none_or(|launcher| Path::new(&launcher).is_file())
    };
    let row = |command: &str, file: &Value| {
        json!({"command": command, "file": file, "present": present(command),
            "marked": command.contains(host_hooks::CLOSED),
            "skillCommand": host_hooks::is_craft_before_skill_command(command)})
    };
    let mut found = json!({"claude": [], "codex": [], "cursor": []});
    for layer in claude["settings"].as_array().into_iter().flatten() {
        for command in layer["failClosed"].as_array().into_iter().flatten() {
            if let Some(command) = command.as_str()
                && (host_hooks::is_craft_before_tool(command, "claude")
                    || host_hooks::is_craft_before_skill_command(command))
            {
                found["claude"]
                    .as_array_mut()
                    .expect("list")
                    .push(row(command, &layer["path"]));
            }
        }
    }
    for entry in codex["failClosed"].as_array().into_iter().flatten() {
        if let Some(command) = entry["command"].as_str()
            && host_hooks::is_craft_before_tool(command, "codex")
        {
            found["codex"]
                .as_array_mut()
                .expect("list")
                .push(row(command, &entry["path"]));
        }
    }
    for overlay in overlays.iter().filter(|o| o["host"] == "cursor") {
        for command in overlay["failClosed"].as_array().into_iter().flatten() {
            if let Some(command) = command.as_str()
                && host_hooks::is_craft_before_tool(command, "cursor")
            {
                found["cursor"]
                    .as_array_mut()
                    .expect("list")
                    .push(row(command, &overlay["path"]));
            }
        }
    }
    found
}

/// Make Craft's safety hook fail closed on each installed host that has a switch: written for
/// Claude Code and Cursor, printed for Codex, whose hook file may be shared, and named as
/// unchanged for the others.
fn write_fail_closed(root: &Path, claude: &Value, codex: &Value, overlays: &[Value]) -> Value {
    let mut done = Vec::new();
    let failed =
        |host: &str, error: String| json!({"host": host, "status": "not-written", "reason": error});
    if claude["packages"].as_array().is_some_and(|p| !p.is_empty()) {
        done.push(match safety_bundle(&claude["packages"]) {
            Some((package, bundle)) => {
                let (command, _) = closed_hook("claude", "before-tool", &package, &bundle);
                let skill = judges_skill_commands(&bundle)
                    .then(|| closed_hook("claude", "before-skill-command", &package, &bundle).0);
                host_hooks::claude(root, &command, skill.as_deref())
                    .unwrap_or_else(|e| failed("claude", e.to_string()))
            }
            None => failed(
                "claude",
                "no installed Craft package whose launcher can fail closed; update Craft and run doctor again".into(),
            ),
        });
    }
    if codex["packages"].as_array().is_some_and(|p| !p.is_empty()) {
        done.push(match safety_bundle(&codex["packages"]) {
            Some((package, bundle)) => {
                let (command, windows) = closed_hook("codex", "before-tool", &package, &bundle);
                // Both commands: the entry may land in a hook file shared across machines.
                let hook = json!({"type": "command", "command": command, "commandWindows": windows, "onFailure": "block"});
                json!({"host": "codex", "status": "printed", "file": ".codex/hooks.json or ~/.codex/hooks.json",
                    "entry": {"hooks": {"PreToolUse": [{"hooks": [hook]}]}},
                    "reason": "Codex keeps project hooks in a file that is often committed, and this hook names this machine's install; add it where it fits and approve it with /hooks"})
            }
            None => failed("codex", "no installed Craft package whose launcher can fail closed; update Craft and run doctor again".into()),
        });
    }
    for overlay in overlays.iter().filter(|o| o["present"] == true) {
        let host = overlay["host"].as_str().unwrap_or_default();
        done.push(if host == "cursor" {
            host_hooks::cursor(root).unwrap_or_else(|e| failed("cursor", e.to_string()))
        } else {
            json!({"host": host, "status": "unsupported", "reason": "the host has no switch that makes a failed hook stop the tool call"})
        });
    }
    json!(done)
}

/// The development build this environment names for hooks to run instead of the bundled
/// runtime. An empty value counts as unset, as the launchers take it.
fn runtime_override() -> Option<Value> {
    let path = std::env::var_os("CRAFT_NATIVE_BINARY").filter(|value| !value.is_empty())?;
    Some(json!({
        "executable": path.to_string_lossy(),
        "file": host_install::override_state(Path::new(&path)),
    }))
}

/// The doctor report for the project at `root`. Each of `writes`, the consumer's consent, is
/// applied first, so the report reads the settings as written.
pub fn run(root: &Path, writes: Writes, live: bool, host: Option<&str>) -> Result<Value, Failure> {
    let root = state::canonical_root(root)?;
    let written = writes
        .deny_secret_files
        .then(|| host_settings::deny(&root, &craft_engine::doctor::CLAUDE_SECRET_DENY))
        .transpose()?;
    let closed_written = writes.fail_closed.then(|| {
        let overlays: Vec<Value> = OVERLAYS
            .iter()
            .map(|(host, relative)| host_install::overlay(host, &root, relative))
            .collect();
        write_fail_closed(
            &root,
            &host_install::claude(&root),
            &host_install::codex(&root),
            &overlays,
        )
    });
    let overlays: Vec<Value> = OVERLAYS
        .iter()
        .map(|(host, relative)| {
            let mut found = host_install::overlay(host, &root, relative);
            compare_files(&mut found["bundles"], |bundle| bundle);
            if *host == "cursor" {
                found["reincluded"] = json!(host_install::cursor_reincluded(&root));
            }
            found
        })
        .collect();
    // The layers as every command reads them; a file that cannot be used is reported, not raised.
    let configuration = match crate::project::layers(
        &root,
        crate::project::Sources::default(),
        false,
        None,
    ) {
        Ok(report) => {
            let settings = crate::project::settings(&root, None).ok();
            let on = |rule: fn(&Value) -> bool| settings.as_ref().is_some_and(rule);
            json!({
                "layers": report["layers"],
                "safety": on(craft_engine::safety::enabled),
                "secretFiles": on(craft_engine::safety::guards_secret_files),
                "failClosed": on(craft_engine::safety::fails_closed),
                "serviceSetup": settings.as_ref().map(|settings| crate::service_setup::proposal(&root, settings, None)),
                "services": settings.as_ref().map(|settings| service_checks(&root, settings, live)),
                "live": live,
            })
        }
        Err(failure) => json!({"error": failure.message}),
    };
    let mut codex = host_install::codex(&root);
    compare_files(&mut codex["packages"], |package| &mut package["bundle"]);
    // The newest install: sessions before it are not this install's gap.
    let installed = codex["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|package| package["enabled"] == "true")
        .filter_map(|package| package["installedMs"].as_i64())
        .max();
    let safety = configuration["safety"] == true;
    if let Some(gap) = crate::hook_gap::found(&root, "codex", None, installed, safety) {
        codex["gap"] = gap;
    }
    let mut claude = host_install::claude(&root);
    compare_files(&mut claude["packages"], |package| &mut package["bundle"]);
    claude["statusLine"] = status_line(&root);
    claude["windows"] = json!(cfg!(windows));
    let host_rules = command_rules(&root, &claude, codex["trust"] == "trusted");
    let fail_closed = fail_closed_facts(&claude, &codex, &overlays);
    let facts = json!({
        "currentHost": host.map(str::to_owned).or_else(invoking_host),
        "configuration": configuration,
        "runtimeOverride": runtime_override(),
        "project": root.to_string_lossy(),
        "craftVersion": crate::telemetry::pack_version(),
        "telemetry": hook_events(&root),
        "claude": claude,
        "codex": codex,
        "overlays": overlays,
        "hostRules": host_rules,
        "failClosed": fail_closed,
    });
    let mut report = craft_engine::doctor::report(&facts);
    if let Some(written) = written {
        report["secretFilesWritten"] = written;
    }
    if let Some(written) = closed_written {
        report["failClosedWritten"] = written;
    }
    Ok(report)
}

/// One line per host and package, then what to do and what stays unknown.
pub fn text(report: &Value) -> String {
    let mut out = format!(
        "craft doctor · {} · craft {}\n",
        report["project"].as_str().unwrap_or("?"),
        report["craftVersion"].as_str().unwrap_or("dev")
    );
    let line = |check: &Value| {
        format!(
            "{} {}: {}",
            match check["status"].as_str() {
                Some("ok") => "ok     ",
                Some("problem") => "PROBLEM",
                Some("off") => "off    ",
                _ => "unknown",
            },
            check["check"].as_str().unwrap_or("?"),
            check["detail"].as_str().unwrap_or_default()
        )
    };
    for host in report["hosts"].as_array().into_iter().flatten() {
        let name = host["host"].as_str().unwrap_or("?");
        if host["status"] == "not-installed" {
            out.push_str(&format!("{name:<9} not installed\n"));
        } else if host["status"] == "install-not-visible" {
            let setting = host["configurationVariable"]
                .as_str()
                .map_or(String::new(), |setting| format!("; check {setting}"));
            out.push_str(&format!(
                "{name:<9} install not visible from this environment{setting}\n"
            ));
        } else {
            out.push_str(&format!(
                "{name:<9} {}\n",
                host["status"].as_str().unwrap_or("?")
            ));
        }
        for package in host["packages"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  {} {}\n",
                package["id"].as_str().unwrap_or("?"),
                package["version"].as_str().unwrap_or("?")
            ));
            for check in package["checks"].as_array().into_iter().flatten() {
                out.push_str(&format!("    {}\n", line(check)));
            }
        }
        for check in host["checks"].as_array().into_iter().flatten() {
            out.push_str(&format!("  {}\n", line(check)));
        }
    }
    let configuration = report["configuration"].as_array().into_iter().flatten();
    for (index, check) in configuration.enumerate() {
        if index == 0 {
            out.push_str("configuration\n");
        }
        out.push_str(&format!("  {}\n", line(check)));
    }
    let written = &report["secretFilesWritten"];
    if let Some(file) = written["file"].as_str() {
        let added: Vec<&str> = written["added"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        out.push_str(&if added.is_empty() {
            format!("wrote nothing: {file} already denies Claude's secret-file reads\n")
        } else {
            format!("wrote to {file}: deny {}\n", added.join(", "))
        });
    }
    for done in report["failClosedWritten"].as_array().into_iter().flatten() {
        let host = done["host"].as_str().unwrap_or("?");
        let file = done["file"].as_str().unwrap_or("?");
        out.push_str(&match done["status"].as_str() {
            Some("written") => format!("fail-closed {host}: wrote the safety hook to {file}\n"),
            Some("already-configured") => {
                format!("fail-closed {host}: wrote nothing, {file} already has it\n")
            }
            Some("printed") => format!(
                "fail-closed {host}: not written ({}); add to {file}:\n{}\n",
                done["reason"].as_str().unwrap_or_default(),
                serde_json::to_string_pretty(&done["entry"]).unwrap_or_default()
            ),
            _ => format!(
                "fail-closed {host}: not changed, {}\n",
                done["reason"].as_str().unwrap_or("unknown")
            ),
        });
    }
    for next in report["next"].as_array().into_iter().flatten() {
        out.push_str(&format!("next: {}\n", next.as_str().unwrap_or_default()));
    }
    let unknown: Vec<&str> = report["unknown"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    out.push_str(&format!("not checked: {}\n", unknown.join("; ")));
    if report["blocking"] == true {
        out.push_str("blocking: an enabled package cannot run here\n");
    }
    out
}

/// Host launch markers identify this invocation; configuration homes alone do not.
/// In a nested environment with both markers, leave the identity unknown unless supplied.
fn invoking_host() -> Option<String> {
    let present = |key| std::env::var_os(key).is_some_and(|value| !value.is_empty());
    match (present("CLAUDECODE"), present("CODEX_THREAD_ID")) {
        (true, false) => Some("claude".into()),
        (false, true) => Some("codex".into()),
        _ => None,
    }
}
