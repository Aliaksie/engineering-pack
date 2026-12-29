//! `craft doctor`: whether each host would run Craft for this project, decided from
//! observations of its install records, settings and Craft's own hook telemetry. Every check
//! is `ok`, `problem`, `unknown` or `off`; only a fact that stops Craft from running where it
//! is enabled (a bundled runtime that is missing, unrunnable or altered, or a registered hook
//! command whose package is gone) is blocking.

use crate::values::version_order;
use serde_json::{Value, json};

pub mod host_rules;

fn check(name: &str, status: &str, detail: impl Into<String>) -> Value {
    json!({"check": name, "status": status, "detail": detail.into()})
}

/// The package name of a host plugin id: `craft-delivery@market` → `craft-delivery`.
fn package(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

/// A bundle's launcher and runtime for this platform: the check and whether it blocks.
fn runtime(bundle: &Value) -> (Value, bool) {
    let executable = bundle["executable"].as_str().unwrap_or("missing");
    let detail = match (bundle["runtime"].as_str(), executable) {
        (Some("missing"), _) => "bundle has no native runtime manifest".to_owned(),
        (Some("unreadable"), _) => "native runtime manifest is unreadable".to_owned(),
        (_, "unsupported-platform") => "no bundled runtime for this platform".to_owned(),
        (_, "ok") if bundle["sha256"] != "ok" => {
            "bundled runtime does not match its manifest digest".to_owned()
        }
        (_, "ok") if bundle["launcher"] != true => "launcher support/craft is missing".to_owned(),
        (_, "ok") => {
            let target = bundle["target"].as_str().unwrap_or("bundled");
            // A release before 0.0.10 put the launcher in `bin/`; its hooks still run it.
            let detail = match bundle["launcherPath"].as_str() {
                Some(earlier) if earlier.starts_with("bin/") => format!(
                    "{target} runtime present, digest matches; launcher {earlier} from a release before 0.0.10 still runs it, and installing the current release moves it to {}",
                    earlier.replacen("bin/", "support/", 1)
                ),
                _ => format!("{target} runtime present, digest matches"),
            };
            return (check("runtime", "ok", detail), false);
        }
        (_, other) => format!("bundled runtime is {other}"),
    };
    (check("runtime", "problem", detail), true)
}

/// How many differing files a check names; `--json` lists them all.
const NAMED_FILES: usize = 10;

/// A bundle's own files beside the digests its build recorded, and whether they differ. A
/// difference is reported and never blocks: Craft still runs, with other guidance than it ships.
fn files(bundle: &Value) -> Option<(Value, bool)> {
    let found = bundle.get("files")?;
    match found["status"].as_str()? {
        "not-recorded" => {
            let detail = "not compared: the release that built this package recorded no checksums of its files";
            return Some((check("files", "unknown", detail), false));
        }
        "compared" => {}
        "too-many-files" => {
            let detail = "not compared: the package's folder holds too many files";
            return Some((check("files", "problem", detail), true));
        }
        _ => {
            let detail = "support/files.json, the record of the package's files, cannot be used";
            return Some((check("files", "problem", detail), true));
        }
    }
    let kinds = ["changed", "missing", "extra", "unreadable"];
    let named: Vec<String> = kinds
        .iter()
        .flat_map(|kind| {
            let paths = found[*kind].as_array().into_iter().flatten();
            paths.filter_map(move |path| Some(format!("{kind} {}", path.as_str()?)))
        })
        .collect();
    if named.is_empty() {
        let detail = "skills, references, hooks and other packaged files match the build";
        return Some((check("files", "ok", detail), false));
    }
    let more = match named.len().saturating_sub(NAMED_FILES) {
        0 => String::new(),
        more => format!(" and {more} more in --json"),
    };
    let shown = &named[..named.len().min(NAMED_FILES)];
    let detail = format!("not as built: {}{more}", shown.join(", "));
    let mut row = check("files", "problem", detail);
    for kind in kinds {
        row[kind] = found[kind].clone();
    }
    Some((row, true))
}

/// What to do about an installed package whose files differ.
fn restore_files(id: &str) -> String {
    format!(
        "Reinstall {id} to restore its files. If you changed one on purpose, move your version to a project or user skill first: an update replaces the package's files"
    )
}

/// One line for the user on `package`, whose running executable is not the one its manifest
/// names: `{version, runs}` are the versions the manifest and the executable state.
pub fn altered_runtime_line(package: &str, found: &Value) -> String {
    let version = found["version"].as_str().unwrap_or("unknown");
    let runs = found["runs"].as_str().unwrap_or("unknown");
    let cause = if version == runs {
        "it was changed after the build".to_owned()
    } else {
        format!(
            "the package is {version} and the runtime {runs}, as an incomplete update leaves them"
        )
    };
    format!(
        "Craft: the runtime of {package} does not match its package's checksum: {cause}. Its hooks still answer, but reinstall the package before relying on them, then start a new session. `craft doctor` checks every installed package."
    )
}

/// The latest hook event of `host` for `name`, from the retained telemetry rows.
fn last_seen<'a>(seen: &'a [Value], host: &str, name: &str) -> Option<&'a Value> {
    seen.iter()
        .filter(|e| e["host"] == host && e["package"] == name)
        .max_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()))
}

/// The version an installed package runs as: the one its bundle states, which hook events
/// record, else the host's own name for the install (a cache folder can be named otherwise).
fn installed_version(found: &Value) -> &Value {
    match &found["bundle"]["packVersion"] {
        Value::String(_) => &found["bundle"]["packVersion"],
        _ => &found["version"],
    }
}

/// What a package's install and its last hook show about whether the host runs it now: the
/// version installed (and when, where the host records it), the version the last hook ran
/// with, an approval the host still waits for, or activation not observed since the install.
struct Activation<'a> {
    host: &'a str,
    name: &'a str,
    version: &'a Value,
    installed_at: &'a Value,
    /// The host skips the package's hooks until the user approves them (Codex).
    approval_pending: bool,
}

/// How to make a host start the installed version: a new session.
fn restart(host: &str) -> &'static str {
    if host == "claude" {
        "run /reload-plugins or restart Claude Code"
    } else {
        "restart the Codex session"
    }
}

/// Whether the host ran this package's hooks, and with which version.
fn firing(seen: &[Value], telemetry: &Value, package: &Activation) -> (Value, Option<String>) {
    let Activation {
        host,
        name,
        version,
        installed_at,
        approval_pending,
    } = *package;
    if telemetry["local"] == false {
        return (
            check("hooks", "unknown", "telemetry is off for this project"),
            None,
        );
    }
    let installed = version.as_str().unwrap_or("?");
    let install = match installed_at.as_str() {
        Some(at) => format!("installed {installed} at {at}"),
        None => format!("installed {installed}"),
    };
    let last = last_seen(seen, host, name);
    let last_hook = last.map(|event| {
        format!(
            "last hook {} at {} ran {}",
            event["lifecycle"].as_str().unwrap_or("event"),
            event["at"].as_str().unwrap_or("?"),
            event["packVersion"].as_str().unwrap_or("unknown")
        )
    });
    if approval_pending {
        let hook = last_hook.map_or(String::new(), |hook| format!("; {hook}"));
        return (
            check(
                "hooks",
                "unknown",
                format!(
                    "{install}{hook}: not active until its hooks are approved, since the host skips them meanwhile"
                ),
            ),
            None,
        );
    }
    let Some(event) = last else {
        let window = telemetry["window"]["first"]
            .as_str()
            .map_or(String::new(), |f| format!(" since {f}"));
        return (
            check(
                "hooks",
                "unknown",
                format!(
                    "{install}; no hook event recorded in this project{window}: activation not observed"
                ),
            ),
            None,
        );
    };
    let last_hook = last_hook.unwrap_or_default();
    let ran = event["packVersion"].as_str().unwrap_or("unknown");
    // An event that names no version is not held against the installed one.
    if ran == installed || ran == "unknown" || version.as_str().is_none() {
        return (
            check("hooks", "ok", format!("{install}; {last_hook}")),
            None,
        );
    }
    let at = event["at"].as_str().and_then(crate::timestamp::parse);
    let since = installed_at.as_str().and_then(crate::timestamp::parse);
    match (at, since) {
        // A hook ran an older version after the install: a session started before it is
        // still running that version.
        (Some(at), Some(since)) if at >= since && version_order(ran, installed).is_lt() => (
            check(
                "hooks",
                "problem",
                format!(
                    "{install}; {last_hook}, after the install: a session started before the install still runs {ran}"
                ),
            ),
            Some(restart(host).into()),
        ),
        // Every hook recorded ran before the install: none of the installed version has run yet.
        (Some(at), Some(since)) if at < since => (
            check(
                "hooks",
                "unknown",
                format!(
                    "{install}; {last_hook}, before the install: no hook has run since, so activation is not observed yet"
                ),
            ),
            Some(format!(
                "Start a new session ({}) so a hook of {name} {installed} runs, then check again",
                restart(host)
            )),
        ),
        // Without an install time, an event of another version says nothing about whether
        // the installed one runs.
        _ => (
            check(
                "hooks",
                "unknown",
                format!(
                    "{install}; {last_hook}, not the installed {installed}: no hook of the installed version is known to have run in this project"
                ),
            ),
            None,
        ),
    }
}
/// Hook evidence distinguishes an install outside this view from one never observed here.
fn absent(host: &str, seen: &[Value]) -> Value {
    let checks: Vec<Value> = seen
        .iter()
        .filter(|event| event["host"] == host)
        .max_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()))
        .map(|event| {
            check(
                "hooks",
                "unknown",
                format!(
                    "last hook {} at {} ran {} {}, but no install was found: installed elsewhere (another user, scope or settings) or removed since",
                    event["lifecycle"].as_str().unwrap_or("event"),
                    event["at"].as_str().unwrap_or("?"),
                    event["package"].as_str().unwrap_or("?"),
                    event["packVersion"].as_str().unwrap_or("?")
                ),
            )
        })
        .into_iter()
        .collect();
    let status = if checks.is_empty() {
        "not-installed"
    } else {
        "install-not-visible"
    };
    let setting = match host {
        "claude" => Some("CLAUDE_CONFIG_DIR"),
        "codex" => Some("CODEX_HOME"),
        _ => None,
    };
    json!({"host": host, "status": status, "configurationVariable": setting, "packages": [], "checks": checks})
}

/// A host's report from its checks: `problem` beats `unknown` beats `ok`.
fn host_status(checks: &[Value]) -> &'static str {
    let has = |s: &str| checks.iter().any(|c| c["status"] == s);
    if has("problem") {
        "problem"
    } else if has("unknown") {
        "unknown"
    } else if has("ok") {
        "ok"
    } else {
        "off"
    }
}

/// Each cached package once, at its newest version, with the older versions the cache keeps:
/// a version Codex no longer loads cannot block a package that runs.
fn newest(found: &[Value]) -> Vec<(&Value, Vec<&str>)> {
    let mut kept: Vec<(&Value, Vec<&str>)> = Vec::new();
    for entry in found {
        let version = |e: &Value| e["version"].as_str().unwrap_or_default().to_owned();
        match kept.iter_mut().find(|(k, _)| k["id"] == entry["id"]) {
            Some((current, older)) => {
                if version_order(&version(entry), &version(current)).is_gt() {
                    older.push(current["version"].as_str().unwrap_or_default());
                    *current = entry;
                } else {
                    older.push(entry["version"].as_str().unwrap_or_default());
                }
            }
            None => kept.push((entry, Vec::new())),
        }
    }
    kept
}

struct Report {
    blocking: bool,
    next: Vec<String>,
}

/// A shell word in single quotes, as `host-setup` quotes the launcher.
fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Claude's status line is how Craft observes context usage there; without it Craft stays
/// silent about compaction. Doctor offers the setup command and never writes settings.
fn status_line(
    facts: &Value,
    project: &Value,
    offer: Option<(&str, &Value)>,
    report: &mut Report,
) -> Option<Value> {
    let (id, found_bundle) = offer?;
    let bundle = found_bundle["path"].as_str()?;
    let installed = found_bundle["packVersion"].as_str();
    let found = &facts["statusLine"];
    if found.is_null() {
        return None;
    }
    if let Some(error) = found["error"].as_str() {
        return Some(check(
            "status-line",
            "unknown",
            format!("Claude settings not readable: {error}"),
        ));
    }
    // The launcher the bundle has: `bin/` in one a release before 0.0.10 installed.
    let launcher = match found_bundle["launcherPath"].as_str() {
        Some(relative) => format!("{bundle}/{relative}"),
        None if facts["windows"] == true => format!("{bundle}/support/craft.cmd"),
        None => format!("{bundle}/support/craft"),
    };
    let name = package(id);
    let setup = format!(
        "{} host-setup --host claude --package {name} --root {}",
        quoted(&launcher),
        quoted(project.as_str().unwrap_or(".")),
    );
    if found["configured"] != true {
        report.next.push(if facts["windows"] == true {
            format!("Optional, so Craft sees context usage and can advise compaction: follow the status-line guidance of {setup}")
        } else {
            format!("Optional, so Craft sees context usage and can advise compaction: {setup} --apply (adds Craft's status line to .claude/settings.local.json; run it without --apply to preview)")
        });
        return Some(check(
            "status-line",
            "off",
            "no status line: Craft sees no context usage in Claude and says nothing about compaction",
        ));
    }
    let source = found["source"].as_str().unwrap_or("Claude settings");
    let Some(current) = found["launcher"].as_str() else {
        return Some(check(
            "status-line",
            "off",
            format!(
                "a custom status line ({source}) is set: Craft sees no context usage unless it calls `craft statusline claude --native-stdin`"
            ),
        ));
    };
    // Setup replaces a status line it wrote; one a user changed is theirs to edit.
    let own = found["own"] == true && facts["windows"] != true;
    let repair = if own {
        format!("{setup} --apply (points Craft's status line at the installed package)")
    } else {
        format!(
            "Set statusLine.command in {source} to: {} statusline claude --package {} --native-stdin",
            quoted(&launcher),
            quoted(name),
        )
    };
    // A stable launcher names the package launcher it runs.
    let runs = match found["runs"].as_str() {
        Some(runs) => format!("{current}, which runs {runs}"),
        None => current.to_string(),
    };
    if found["present"] != true {
        report.next.push(repair);
        return Some(check(
            "status-line",
            "problem",
            format!(
                "the status line runs {runs}, which no longer exists: Claude shows no status line and Craft sees no context usage"
            ),
        ));
    }
    // Any copy of the installed version is fine (a marketplace directory, the host's cache).
    let ran = found["packVersion"].as_str();
    match ran {
        Some(version) if Some(version) == installed => {
            // Set up before the stable launcher: the next update removes what it runs.
            if own && found["stable"] != true {
                report.next.push(format!(
                    "So Craft's status line keeps working after the next update: {setup} --apply"
                ));
            }
            Some(check(
                "status-line",
                "ok",
                format!("Craft's status line ({source}) reports context usage"),
            ))
        }
        Some(version) => {
            report.next.push(repair);
            Some(check(
                "status-line",
                "problem",
                format!(
                    "the status line runs craft {version} from {runs}, not the installed {}",
                    installed.unwrap_or("version")
                ),
            ))
        }
        None => Some(check(
            "status-line",
            "unknown",
            format!("the status line runs {runs}, whose version cannot be read"),
        )),
    }
}

fn claude(
    facts: &Value,
    project: &Value,
    seen: &[Value],
    telemetry: &Value,
    report: &mut Report,
) -> Value {
    if facts["installed"] != true || facts["packages"].as_array().is_none_or(Vec::is_empty) {
        return absent("claude", seen);
    }
    let layers = facts["settings"].as_array().cloned().unwrap_or_default();
    let mut packages = Vec::new();
    let mut enabled_ids: Vec<&str> = Vec::new();
    let mut offer: Option<(&str, &Value)> = None;
    for found in facts["packages"].as_array().into_iter().flatten() {
        let id = found["id"].as_str().unwrap_or_default();
        // Settings merge key by key; the last layer naming the plugin decides.
        let decided = layers.iter().rev().find_map(|layer| {
            layer["enabledPlugins"]
                .get(id)
                .map(|v| (v.clone(), layer["layer"].clone()))
        });
        let mut checks = Vec::new();
        let enabled = match &decided {
            Some((Value::Bool(true), layer)) => {
                checks.push(check(
                    "enabled",
                    "ok",
                    format!("enabled in {} settings", layer.as_str().unwrap_or("?")),
                ));
                true
            }
            Some((_, layer)) => {
                checks.push(check(
                    "enabled",
                    "off",
                    format!("disabled in {} settings", layer.as_str().unwrap_or("?")),
                ));
                false
            }
            None => {
                checks.push(check("enabled", "unknown", "no enabledPlugins entry in user, project or local settings (managed settings and --settings not inspected)"));
                true
            }
        };
        if enabled {
            enabled_ids.push(id);
            if offer.is_none() && found["bundle"]["path"].is_string() {
                offer = Some((id, &found["bundle"]));
            }
            let (runtime, blocks) = runtime(&found["bundle"]);
            if blocks {
                report.blocking = true;
                report.next.push(format!(
                    "Reinstall {id}: Claude Code refuses actions whose hook command fails"
                ));
            }
            checks.push(runtime);
            let activation = Activation {
                host: "claude",
                name: package(id),
                version: installed_version(found),
                installed_at: &found["installedAt"],
                approval_pending: false,
            };
            let (hooks, next) = firing(seen, telemetry, &activation);
            checks.push(hooks);
            report.next.extend(next);
            if let Some((files, differ)) = files(&found["bundle"]) {
                checks.push(files);
                report.next.extend(differ.then(|| restore_files(id)));
            }
        }
        let status = host_status(&checks);
        packages.push(json!({"id": id, "scope": found["scope"], "version": found["version"], "status": status, "checks": checks}));
    }
    let mut checks = Vec::new();
    let registered: Vec<String> = layers
        .iter()
        .filter(|layer| {
            layer["commands"].as_array().into_iter().flatten().any(|c| {
                c.as_str()
                    .is_some_and(|c| c.contains(" hook claude ") && c.contains("craft"))
            })
        })
        .filter_map(|layer| layer["layer"].as_str().map(str::to_owned))
        .collect();
    if registered.is_empty() {
        checks.push(check(
            "duplicates",
            "ok",
            "no Craft hook command in Claude settings files",
        ));
    } else {
        checks.push(check(
            "duplicates",
            "problem",
            format!(
                "Craft hook commands also registered in {} settings: those events run twice",
                registered.join(", ")
            ),
        ));
    }
    // One package id enabled at several scopes is one plugin; only distinct ids that name the
    // same package come from two marketplaces.
    enabled_ids.sort_unstable();
    enabled_ids.dedup();
    let mut names: Vec<&str> = enabled_ids.iter().map(|id| package(id)).collect();
    names.sort_unstable();
    names.dedup();
    if names.len() < enabled_ids.len() {
        checks.push(check(
            "duplicates",
            "problem",
            "the same Craft package is enabled from two marketplaces; one copy's hooks do not run",
        ));
    }
    // Claude Code labels every PreToolUse denial this way, whether the hook answers with a JSON
    // permission decision or exit code 2, Craft's or not; the user should not read it as a fault.
    if !enabled_ids.is_empty() {
        checks.push(check(
            "refusals",
            "ok",
            "Claude Code shows a refused tool call as \"PreToolUse:<tool> hook error: <reason>\" for any hook (checked on 2.1.327); for Craft it is a refusal by policy, not a failed hook, and the model gets the reason",
        ));
    }
    checks.extend(status_line(facts, project, offer, report));
    let mut all: Vec<Value> = checks.clone();
    for p in &packages {
        all.extend(p["checks"].as_array().cloned().unwrap_or_default());
    }
    json!({"host": "claude", "status": host_status(&all), "packages": packages, "checks": checks})
}

/// Whether Codex would run a package's hooks: each needs a recorded approval, and Codex ties
/// an approval to the plugin's files, so one given to other content (before an update) no
/// longer counts and its hook is skipped without a message.
fn approval(found: &Value, id: &str, hooks: u64, report: &mut Report) -> Value {
    let missing = found["unapproved"].as_u64().unwrap_or(0);
    if missing > 0 {
        report.next.push(format!(
            "Review and trust {id} hooks in Codex with {}",
            crate::hook_gap::trust_place("codex")
        ));
        return check(
            "approval",
            "problem",
            format!("{missing} of {hooks} hooks have no recorded approval (observed layout)"),
        );
    }
    let stale = found["staleApprovals"].as_u64().unwrap_or(0);
    if stale > 0 {
        report.next.push(format!(
            "Trust {id} hooks again in Codex with {}: an approval covers the plugin content it was given to, so each update needs a new one",
            crate::hook_gap::trust_place("codex")
        ));
        return check(
            "approval",
            "problem",
            format!(
                "{stale} of {hooks} hook approvals were given to other plugin content (the plugin changed since; compared as Codex 0.167 fingerprints a plugin): Codex skips those hooks until they are approved again"
            ),
        );
    }
    let content = &found["approvedContent"];
    match (content.as_str(), content["error"].as_str()) {
        (Some("match"), _) => check(
            "approval",
            "ok",
            format!("{hooks} hook approvals recorded, given to the installed plugin content"),
        ),
        (_, Some(error)) => check(
            "approval",
            "unknown",
            format!(
                "{hooks} hook approvals recorded; the plugin content could not be compared ({error})"
            ),
        ),
        _ => check(
            "approval",
            "ok",
            format!(
                "{hooks} hook approvals recorded (this Codex recorded no plugin content with them; observed layout)"
            ),
        ),
    }
}

fn codex(facts: &Value, seen: &[Value], telemetry: &Value, report: &mut Report) -> Value {
    let cached = facts["packages"].as_array().map_or(&[][..], Vec::as_slice);
    // Enabled in the configuration, absent from the plugin cache: Codex loads nothing of it
    // and says nothing, so Craft is silent without any failure to see.
    let uncached: Vec<&str> = facts["configured"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|plugin| plugin["enabled"] == "true")
        .filter_map(|plugin| plugin["id"].as_str())
        .filter(|id| !cached.iter().any(|package| package["id"] == *id))
        .collect();
    if facts["installed"] != true || (cached.is_empty() && uncached.is_empty()) {
        return absent("codex", seen);
    }
    let mut checks = Vec::new();
    if !uncached.is_empty() {
        checks.push(check(
            "installed",
            "problem",
            format!(
                "{} enabled in config.toml but not in the plugin cache: Codex loads none of its skills or hooks",
                uncached.join(", ")
            ),
        ));
        report.next.push(format!(
            "Install what config.toml enables, then restart Codex: {}",
            uncached
                .iter()
                .map(|id| format!("`codex plugin add {id}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    match facts["trust"].as_str() {
        Some("trusted") => checks.push(check("trust", "ok", "project trusted")),
        Some(level) => checks.push(check(
            "trust",
            "problem",
            format!("project {level}: Codex skips the project's .codex layers and AGENTS.md"),
        )),
        None => checks.push(check(
            "trust",
            "unknown",
            "no trust entry for this exact path (a parent entry may apply)",
        )),
    }
    if facts["hooksFeature"] == "false" {
        checks.push(check(
            "hooks-feature",
            "problem",
            "[features] hooks = false: no plugin hook runs",
        ));
        report
            .next
            .push("Remove `hooks = false` from [features] in the Codex config".into());
    }
    let mut packages = Vec::new();
    for (found, older) in newest(cached) {
        let id = found["id"].as_str().unwrap_or_default();
        let mut pchecks = Vec::new();
        let enabled = match found["enabled"].as_str() {
            Some("true") => {
                pchecks.push(check("enabled", "ok", "enabled in config.toml"));
                true
            }
            Some(_) => {
                pchecks.push(check("enabled", "off", "disabled in config.toml"));
                false
            }
            None => {
                pchecks.push(check(
                    "enabled",
                    "off",
                    "in the plugin cache, not configured in config.toml",
                ));
                false
            }
        };
        if enabled {
            let (runtime, blocks) = runtime(&found["bundle"]);
            if blocks {
                report.blocking = true;
                report.next.push(format!(
                    "Reinstall {id}: its bundled runtime cannot run here"
                ));
            }
            pchecks.push(runtime);
            let hooks = found["hooks"].as_u64().unwrap_or(0);
            let approved = approval(found, id, hooks, report);
            let approval_pending = approved["status"] == "problem";
            pchecks.push(approved);
            // When Codex cached this version, as the plugin's files record it.
            let installed_at = found["installedMs"]
                .as_i64()
                .map_or(Value::Null, |ms| json!(crate::timestamp::format(ms)));
            let activation = Activation {
                host: "codex",
                name: package(id),
                version: installed_version(found),
                installed_at: &installed_at,
                approval_pending,
            };
            let (firing, next) = firing(seen, telemetry, &activation);
            pchecks.push(firing);
            report.next.extend(next);
            if let Some((files, differ)) = files(&found["bundle"]) {
                pchecks.push(files);
                report.next.extend(differ.then(|| restore_files(id)));
            }
        }
        let mut entry = json!({"id": id, "version": found["version"], "status": host_status(&pchecks), "checks": pchecks});
        if !older.is_empty() {
            entry["olderCachedVersions"] = json!(older);
        }
        packages.push(entry);
    }
    let duplicated: Vec<&str> = facts["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| {
            c["command"]
                .as_str()
                .is_some_and(|c| c.contains(" hook codex ") && c.contains("craft"))
        })
        .filter_map(|c| c["path"].as_str())
        .collect();
    if duplicated.is_empty() {
        checks.push(check(
            "duplicates",
            "ok",
            "no Craft hook command in Codex hook files",
        ));
    } else {
        checks.push(check(
            "duplicates",
            "problem",
            format!(
                "Craft hook commands also in {}: Codex runs every matching hook",
                duplicated.join(", ")
            ),
        ));
    }
    // Codex's own session records against the hook telemetry: sessions since the last hook
    // that ran none show it skipping them now, whatever the cause.
    if let Some(gap) = facts.get("gap").filter(|gap| gap.is_object()) {
        let count = gap["sessions"].as_u64().unwrap_or(0);
        checks.push(check(
            "sessions",
            "problem",
            format!(
                "{count} Codex session{} in this project since {} ran no Craft hook{}",
                if count == 1 { "" } else { "s" },
                gap["first"].as_str().unwrap_or("?"),
                if gap["safety"] == true {
                    ": the safety policy checked none of their commands"
                } else {
                    ""
                }
            ),
        ));
        report.next.push(format!(
            "Trust Craft's hooks in Codex with {}, then start a new session",
            crate::hook_gap::trust_place("codex")
        ));
    }
    let mut all = checks.clone();
    for p in &packages {
        all.extend(p["checks"].as_array().cloned().unwrap_or_default());
    }
    json!({"host": "codex", "status": host_status(&all), "packages": packages, "checks": checks})
}

/// A repository overlay (Cursor, Copilot CLI, Gemini CLI): its bundles and whether it fired.
fn overlay(facts: &Value, seen: &[Value], telemetry: &Value, report: &mut Report) -> Value {
    let host = facts["host"].as_str().unwrap_or_default();
    if facts["present"] != true {
        let mut report = absent(host, seen);
        report
            .as_object_mut()
            .expect("host report")
            .remove("packages");
        return report;
    }
    let mut checks = Vec::new();
    if let Some(error) = facts["error"].as_str() {
        checks.push(check("overlay", "problem", error));
    }
    for bundle in facts["bundles"].as_array().into_iter().flatten() {
        let (mut runtime, blocks) = runtime(bundle);
        runtime["detail"] = json!(format!(
            "{}: {}",
            bundle["path"].as_str().unwrap_or("?"),
            runtime["detail"].as_str().unwrap_or_default()
        ));
        if blocks {
            report.blocking = true;
            report.next.push(format!("Rebuild or reinstall the {host} overlay: a hook command's package has no runnable runtime"));
        }
        checks.push(runtime);
        if let Some((mut files, differ)) = files(bundle) {
            let path = bundle["path"].as_str().unwrap_or("?");
            files["detail"] = json!(format!(
                "{path}: {}",
                files["detail"].as_str().unwrap_or_default()
            ));
            checks.push(files);
            report
                .next
                .extend(differ.then(|| restore_files(&format!("the {host} overlay's {path}"))));
        }
    }
    let fired = seen
        .iter()
        .filter(|e| e["host"] == host)
        .max_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    checks.push(match (telemetry["local"] == false, fired) {
        (true, _) => check("hooks", "unknown", "telemetry is off for this project"),
        (false, Some(event)) => check(
            "hooks",
            "ok",
            format!(
                "last hook {} at {} ran {}",
                event["lifecycle"].as_str().unwrap_or("event"),
                event["at"].as_str().unwrap_or("?"),
                event["packVersion"].as_str().unwrap_or("?")
            ),
        ),
        (false, None) => check("hooks", "unknown", "no hook event recorded in this project"),
    });
    json!({"host": host, "status": host_status(&checks), "path": facts["path"], "checks": checks})
}

/// The runtime override of doctor's own environment. A runnable one is a choice, not damage,
/// but no checksum check covers it; one the launchers cannot run as named is a problem. The
/// host's environment can differ, so nothing is said when doctor sees none.
fn runtime_override(found: &Value, report: &mut Report) -> Option<Value> {
    let path = found["executable"].as_str()?;
    let file = found["file"].as_str()?;
    let (status, said) = match file {
        "runnable" => (
            "unknown",
            format!(
                "hooks and launchers started with this value run {path} instead of the bundled runtime, and no package checksum covers it"
            ),
        ),
        "not-executable" => (
            "problem",
            format!(
                "it names {path}, which is not executable: sh hook commands and launchers set the executable bit where they can and run it, while Craft's OpenCode plugin gets no runtime"
            ),
        ),
        "relative" => (
            "problem",
            format!(
                "it names {path}, which is not an absolute path: each hook resolves it for itself, so what runs, if anything, depends on the directory and PATH"
            ),
        ),
        _ => (
            "problem",
            format!(
                "it names {path}, which is not a file: hooks and launchers started with this value get no runtime and do not fall back to the bundled one"
            ),
        ),
    };
    if status == "problem" {
        report.next.push(
            "Unset CRAFT_NATIVE_BINARY, or set it to the absolute path of an executable craft build, where your hosts start".into(),
        );
    }
    let mut row = check(
        "runtime-override",
        status,
        format!(
            "CRAFT_NATIVE_BINARY is set where doctor runs: {said}. A host started from another environment may see another value"
        ),
    );
    row["executable"] = json!(path);
    row["file"] = json!(file);
    Some(row)
}

/// What the configuration layers say about this project: a file that cannot be used, fields
/// of an organization or user file this build left out, and a safety policy no host hook has
/// applied here yet.
fn configuration(facts: &Value, hosts: &[Value], report: &mut Report) -> Vec<Value> {
    let found = &facts["configuration"];
    let mut checks = Vec::new();
    if let Some(error) = found["error"].as_str() {
        checks.push(check("layers", "problem", error));
        report.next.push(
            "Fix the configuration file named above: until it loads, hooks deliver nothing and say so".into(),
        );
        return checks;
    }
    let read: Vec<String> = found["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|layer| matches!(layer["state"].as_str(), Some("loaded" | "pinned")))
        .filter_map(|layer| {
            let name = layer["name"].as_str()?;
            Some(match layer["state"].as_str() {
                Some("pinned") => format!("{name} (the project's pinned copy)"),
                _ => name.to_string(),
            })
        })
        .collect();
    if !read.is_empty() {
        checks.push(check(
            "layers",
            "ok",
            format!(
                "settings read from: {} (`craft config` explains each value)",
                read.join(", ")
            ),
        ));
    }
    for layer in found["layers"].as_array().into_iter().flatten() {
        if layer["pin"]["state"] == "differs" {
            checks.push(check(
                "layers",
                "problem",
                format!(
                    "{} differs from {}: CI and teammates without that file get the older organization layer",
                    layer["pin"]["file"].as_str().unwrap_or("?"),
                    layer["file"].as_str().unwrap_or("?"),
                ),
            ));
            report.next.push(
                "Run `craft config --sync --apply` and commit .craft/organization.json".into(),
            );
        }
        let ignored: Vec<&str> = layer["ignored"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !ignored.is_empty() {
            checks.push(check(
                "layers",
                "unknown",
                format!(
                    "{} layer {}: {} not known to craft {} and ignored (a newer build may read it; otherwise misspelled)",
                    layer["name"].as_str().unwrap_or("?"),
                    layer["file"].as_str().unwrap_or("?"),
                    ignored.join(", "),
                    facts["craftVersion"].as_str().unwrap_or("dev"),
                ),
            ));
        }
    }
    // A code host or tracker binding the machine's facts support and the project lacks.
    if let Some(line) = crate::services::discovery::line(&found["serviceSetup"]) {
        checks.push(check("services", "unknown", line));
        report.next.push(
            "Review `craft service-setup`, then add it with `craft service-setup --apply`".into(),
        );
    }
    // What each configured code host or tracker's check read found.
    for service in found["services"].as_array().into_iter().flatten() {
        let name = service["service"].as_str().unwrap_or("?");
        let code = service["code"].as_str().unwrap_or("not-checked");
        let (status, detail) = match code {
            "ok" => (
                "ok",
                service["detail"].as_str().unwrap_or_default().to_string(),
            ),
            "not-checked" => (
                "unknown",
                format!(
                    "not checked: {}",
                    service["reason"].as_str().unwrap_or("no read was run")
                ),
            ),
            _ => (
                "problem",
                match service["said"].as_str() {
                    Some(said) => format!(
                        "{code}: {} (it said: {said})",
                        service["detail"].as_str().unwrap_or_default()
                    ),
                    None => format!("{code}: {}", service["detail"].as_str().unwrap_or_default()),
                },
            ),
        };
        let mut row = check("services", status, format!("{name}: {detail}"));
        row["service"] = json!(name);
        row["code"] = json!(code);
        checks.push(row);
        if let Some(fix) = service["fix"].as_str() {
            report.next.push(format!("{name}: {fix}"));
        }
    }
    // With telemetry off nothing is recorded, so nothing is known either way.
    if found["safety"] == true && facts["telemetry"]["local"] != false {
        for host in hosts {
            if matches!(
                host["status"].as_str(),
                Some("not-installed" | "install-not-visible" | "off")
            ) {
                continue;
            }
            let own = host["checks"].as_array().into_iter().flatten();
            let packaged = host["packages"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|package| package["checks"].as_array().into_iter().flatten());
            let mut hooks = own
                .chain(packaged)
                .filter(|c| c["check"] == "hooks")
                .peekable();
            if hooks.peek().is_some() && !hooks.any(|c| c["status"] == "ok") {
                checks.push(check(
                    "safety",
                    "unknown",
                    format!(
                        "the safety policy is on, but no hook of the installed {} package is known to have run in this project: until one does, {} commands are not checked against it",
                        host["host"].as_str().unwrap_or("host"),
                        host["host"].as_str().unwrap_or("its"),
                    ),
                ));
            }
        }
    }
    checks.extend(hook_failure(facts, hosts, report));
    checks.extend(secret_files(facts, hosts, report));
    checks.extend(command_rules(facts, hosts));
    checks
}

/// With the safety policy on, per installed host that enforces it: whether its safety hook fails open or
/// closed, against `safety.hookFailure`, and how the host can switch hooks off and how to
/// tell. A switch found on is a problem: Craft's hooks, the safety policy among them, do not run.
fn hook_failure(facts: &Value, hosts: &[Value], report: &mut Report) -> Vec<Value> {
    // A fail-closed hook whose install is gone stops every tool call, whatever else holds:
    // the host need not look installed any more, nor the policy be on.
    let mut checks = Vec::new();
    let mut stopped = Vec::new();
    for (name, rows) in facts["failClosed"].as_object().into_iter().flatten() {
        let gone = rows
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["present"] != true && (name != "cursor" || row["marked"] == true));
        if let Some(gone) = gone {
            let file = gone["file"].as_str().unwrap_or("its settings");
            report.next.push(format!(
                "Run `craft doctor --fail-closed` from a terminal to point the fail-closed hook at the current install, or remove it from {file}"
            ));
            checks.push(check(
                &format!("hook-failure-{name}"),
                "problem",
                format!("the fail-closed safety hook in {file} runs an install that is gone, so {name} stops every tool call"),
            ));
            stopped.push(name.as_str());
        }
    }
    if facts["configuration"]["safety"] != true {
        return checks;
    }
    let requested = facts["configuration"]["failClosed"] == true;
    for host in hosts {
        let name = host["host"].as_str().unwrap_or_default();
        if stopped.contains(&name) {
            continue;
        }
        if matches!(
            host["status"].as_str(),
            Some("not-installed" | "install-not-visible" | "off")
        ) {
            continue;
        }
        let table = &crate::skills::hosts()[name];
        if table["events"]["before-tool"]["deny"] != true {
            continue;
        }
        if let Some(layer) = switched_off(facts, name) {
            checks.push(check(
                &format!("hooks-off-{name}"),
                "problem",
                format!("disableAllHooks is set in {layer}: {name} runs no hook, so Craft's safety policy and routing are off"),
            ));
            report.next.push(format!(
                "Remove disableAllHooks from {layer} for Craft's hooks to run"
            ));
        } else if let Some(off) = table["hooksOff"].as_object() {
            checks.push(check(
                &format!("hooks-off-{name}"),
                "ok",
                format!(
                    "how {name} can switch hooks off: {} To tell: {}",
                    off.get("how")
                        .and_then(Value::as_str)
                        .unwrap_or("not recorded."),
                    off.get("tell")
                        .and_then(Value::as_str)
                        .unwrap_or("not recorded."),
                ),
            ));
        }
        checks.push(failure_mode(facts, name, table, requested, report));
    }
    checks
}

/// The settings file that switches every hook of `host` off, if one does.
fn switched_off(facts: &Value, host: &str) -> Option<String> {
    let layers: Vec<&Value> = match host {
        "claude" => facts["claude"]["settings"].as_array()?.iter().collect(),
        _ => facts["overlays"]
            .as_array()?
            .iter()
            .filter(|overlay| overlay["host"] == host)
            .collect(),
    };
    layers
        .into_iter()
        .find(|layer| layer["disableAllHooks"] == true)
        .and_then(|layer| layer["path"].as_str().map(str::to_owned))
}

fn failure_mode(
    facts: &Value,
    host: &str,
    table: &Value,
    requested: bool,
    report: &mut Report,
) -> Value {
    let name = format!("hook-failure-{host}");
    // Cursor's own entries count once the launcher is told to fail as well; one whose install
    // is gone was reported before.
    let (skill, closed): (Vec<&Value>, Vec<&Value>) = facts["failClosed"][host]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| host != "cursor" || row["marked"] == true)
        .partition(|row| row["skillCommand"] == true);
    if let Some(row) = closed.first() {
        let file = row["file"].as_str().unwrap_or("?");
        let detail = format!(
            "closed: a safety hook that cannot start, crashes or times out stops the tool call (set in {file})"
        );
        // Set up by a release that did not judge the commands of a loading skill.
        if skill.is_empty() && table["events"]["before-skill-command"]["deny"] == true {
            if requested {
                report.next.push("Run `craft doctor --fail-closed` again so a failed safety hook also stops the commands a skill runs while it loads".into());
            }
            return check(
                &name,
                if requested { "problem" } else { "ok" },
                format!("{detail}; a command a skill runs while it loads still runs"),
            );
        }
        return check(&name, "ok", detail);
    }
    let switch = table["failure"]["closed"].as_object();
    let open = match table["failure"]["default"].as_str() {
        Some("open") => {
            "open: a safety hook that fails or times out lets the tool call run".to_owned()
        }
        Some("mixed") => format!(
            "{} {}",
            "mixed:",
            table["failure"]["detail"].as_str().unwrap_or("")
        ),
        _ => "not recorded: how the host treats a failed safety hook is unknown".to_owned(),
    };
    match (requested, switch) {
        (true, Some(_)) => {
            report.next.push(if host == "codex" {
                "Add the hook `craft doctor --fail-closed` prints to a Codex hook file, then approve it with /hooks".into()
            } else {
                "Run `craft doctor --fail-closed` so a failed safety hook stops the tool call, as safety.hookFailure asks".into()
            });
            check(
                &name,
                "problem",
                format!("safety.hookFailure is closed, but {open}"),
            )
        }
        (true, None) => check(
            &name,
            "off",
            format!("safety.hookFailure is closed, but {host} has no switch for it; {open}"),
        ),
        (false, _) => check(&name, "ok", open),
    }
}

/// How many host rules one check lists before counting the rest.
const LISTED_RULES: usize = 12;

/// One host rule beside Craft's policy: `forbid `git push --force:*` (project): Craft asks
/// (force-push)`.
fn command_rule(found: &Value) -> String {
    let craft = &found["craft"];
    let beside = match (craft["outcome"].as_str(), craft["rule"].as_str()) {
        (Some(outcome), Some(rule)) => format!("Craft: {outcome} ({rule})"),
        _ if craft["decision"] == "allow" => "Craft: allow".to_owned(),
        _ => "Craft: not compared, no literal prefix".to_owned(),
    };
    format!(
        "{} `{}` ({}): {beside}",
        found["outcome"].as_str().unwrap_or("?"),
        found["pattern"].as_str().unwrap_or("?"),
        found["source"].as_str().unwrap_or("?"),
    )
}

/// What a host's own settings forbid, ask about or allow for shell commands, each beside the
/// outcome Craft's policy gives the command the rule names. Listed for the hosts installed
/// for the project; a host whose rules live only on its command line, or whose files this
/// build does not read, is `unknown`. Only while Craft's safety policy is on; nothing here
/// judges either set of rules.
fn command_rules(facts: &Value, hosts: &[Value]) -> Vec<Value> {
    let active = |name: &str| {
        hosts.iter().any(|host| {
            host["host"] == name
                && !matches!(
                    host["status"].as_str(),
                    Some("not-installed" | "install-not-visible" | "off")
                )
        })
    };
    let mut checks = Vec::new();
    if facts["configuration"]["safety"] != true {
        return checks;
    }
    let found = &facts["hostRules"];
    for (host, name, label, unread) in [
        (
            "claude",
            "host-rules",
            "Claude's own settings",
            "managed settings not inspected",
        ),
        (
            "codex",
            "host-rules-codex",
            "Codex's rules files",
            "Team Config and rules given for one run not inspected",
        ),
        (
            "gemini",
            "host-rules-gemini",
            "Gemini CLI's policy files",
            "rules from extensions not inspected",
        ),
    ] {
        if !active(host) {
            continue;
        }
        let rules: Vec<&Value> = found[host]["rules"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        let skipped: Vec<&str> = found[host]["notLoaded"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut notes = vec![unread.to_owned()];
        if !skipped.is_empty() {
            notes.push(format!("{} not loaded by the host", skipped.join(", ")));
        }
        let unread: Vec<&str> = found[host]["unread"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !unread.is_empty() {
            notes.push(format!("{} could not be read", unread.join(", ")));
        }
        // What the host stops, and the commands it allows that Craft's policy still stops.
        let stops = |rule: &&Value| rule["outcome"] != "allow";
        let overridden =
            |rule: &&Value| rule["outcome"] == "allow" && rule["craft"]["decision"] == "deny";
        let blocking: Vec<&Value> = rules.iter().copied().filter(stops).collect();
        let allowed = rules.len() - blocking.len();
        let shown: Vec<&Value> = blocking
            .iter()
            .copied()
            .chain(rules.iter().copied().filter(overridden))
            .collect();
        let mut listed: Vec<String> = shown
            .iter()
            .take(LISTED_RULES)
            .map(|r| command_rule(r))
            .collect();
        if shown.len() > LISTED_RULES {
            listed.push(format!("{} more in `--json`", shown.len() - LISTED_RULES));
        }
        let stopped = rules.iter().copied().filter(overridden).count();
        if allowed > 0 {
            notes.insert(
                0,
                format!("{allowed} allow rules, {stopped} of them for commands Craft's policy still stops"),
            );
        }
        let summary = if blocking.is_empty() {
            format!("{label} block no shell command")
        } else {
            format!(
                "{label} forbid or ask about {} shell commands",
                blocking.len()
            )
        };
        let detail = if listed.is_empty() {
            format!(
                "{summary}, so only Craft's rules stop commands there ({})",
                notes.join("; ")
            )
        } else {
            format!("{summary}: {} ({})", listed.join("; "), notes.join("; "))
        };
        let mut entry = check(name, if blocking.is_empty() { "off" } else { "ok" }, detail);
        if !rules.is_empty() {
            entry["rules"] = json!(rules);
        }
        checks.push(entry);
    }
    if active("copilot") {
        checks.push(check(
            "host-rules-copilot",
            "unknown",
            "Copilot CLI takes shell deny and allow rules on its command line (`--deny-tool`, `--allow-tool`), which doctor cannot see; Craft's rules apply beside them",
        ));
    }
    if active("cursor") {
        checks.push(check(
            "host-rules-cursor",
            "unknown",
            "Cursor's own shell permissions are not inspected; Craft's rules apply beside them",
        ));
    }
    checks
}

/// Claude's own deny rules for secret files, which `doctor` offers and writes to the project's
/// local Claude settings only when asked with `--deny-secret-files`.
pub const CLAUDE_SECRET_DENY: [&str; 5] = [
    "Read(**/.env)",
    "Read(**/.env.local)",
    "Read(**/*.key)",
    "Read(~/.ssh/id_*)",
    "Read(~/.aws/credentials)",
];

/// The Codex permission profile entry that keeps `.env` files from commands, for `doctor`
/// to offer.
const CODEX_SECRET_DENY: &str =
    r#""**/*.env" = "deny" under [permissions.<profile>.filesystem.":workspace_roots"]"#;

/// Whether each installed host's own controls also keep `.env` files from the model while
/// Craft's secret-file rule is in force. The rule is a hook guardrail; a host deny rule,
/// permission profile or ignore list is the boundary, and only the consumer sets one.
fn secret_files(facts: &Value, hosts: &[Value], report: &mut Report) -> Vec<Value> {
    if facts["configuration"]["secretFiles"] != true {
        return Vec::new();
    }
    let installed = |name: &str| {
        hosts.iter().any(|host| {
            host["host"] == name
                && !matches!(
                    host["status"].as_str(),
                    Some("not-installed" | "install-not-visible" | "off")
                )
        })
    };
    let mut checks = Vec::new();
    if installed("claude") {
        checks.push(claude_secret_files(facts, report));
    }
    if installed("codex") {
        checks.push(codex_secret_files(&facts["codex"], report));
    }
    let cursor = facts["overlays"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|overlay| overlay["host"] == "cursor" && overlay["present"] == true);
    if let Some(cursor) = cursor {
        checks.push(cursor_secret_files(cursor, report));
    }
    checks
}

fn claude_secret_files(facts: &Value, report: &mut Report) -> Value {
    let denying: Vec<&str> = facts["claude"]["settings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|layer| {
            layer["deny"].as_array().into_iter().flatten().any(|rule| {
                rule.as_str()
                    .is_some_and(|rule| rule.starts_with("Read(") && rule.contains(".env"))
            })
        })
        .filter_map(|layer| layer["layer"].as_str())
        .collect();
    if !denying.is_empty() {
        return check(
            "secret-files",
            "ok",
            format!(
                "Claude's own deny rules ({} settings) refuse reading .env files; Craft's rule asks about the other secret files its hook sees",
                denying.join(", ")
            ),
        );
    }
    let snippet = json!({"permissions": {"deny": CLAUDE_SECRET_DENY}});
    report.next.push(format!(
        "Optional, for a boundary on secret files in Claude: run `craft doctor --deny-secret-files` to add {snippet} to .claude/settings.local.json, keeping its other rules, or add it to .claude/settings.json or your user settings yourself; without that option Craft does not write it"
    ));
    check(
        "secret-files",
        "off",
        "only Craft's hook guards secret files in Claude, a guardrail: no Claude deny rule for .env files in user, project or local settings (managed settings not inspected), so a read the hook cannot see, such as a script, is not stopped",
    )
}

/// The profile `default_permissions` selects and the `.env` paths it denies. A profile chosen
/// for one run on the command line or set by managed requirements is not seen.
fn codex_secret_files(codex: &Value, report: &mut Report) -> Value {
    let profile = codex["defaultPermissions"].as_str().unwrap_or_default();
    let prefix = format!("permissions.{profile}.filesystem.");
    let denied: Vec<&str> = codex["denied"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|key| key.strip_prefix(&prefix))
        .filter(|_| !profile.is_empty())
        .map(|path| path.strip_prefix(":workspace_roots.").unwrap_or(path))
        .filter(|path| path.contains(".env"))
        .collect();
    if !denied.is_empty() {
        return check(
            "secret-files-codex",
            "ok",
            format!(
                "Codex's permission profile `{profile}` denies {}; Craft's rule refuses the other secret files its hook sees",
                denied.join(", ")
            ),
        );
    }
    report.next.push(format!(
        "Optional, for a boundary on secret files in Codex (permission profiles, beta): in config.toml set {CODEX_SECRET_DENY} for the profile `default_permissions` selects; Craft does not write it"
    ));
    check(
        "secret-files-codex",
        "off",
        "only Craft's hook guards secret files in Codex, a guardrail: the permission profile config.toml selects by default denies no .env path (a profile chosen for one run and managed requirements are not inspected), so a read the hook cannot see, such as a script, is not stopped",
    )
}

/// Cursor keeps `.env*` files from its Agent by default; a `.cursorignore` line can take
/// them back out.
fn cursor_secret_files(cursor: &Value, report: &mut Report) -> Value {
    let reincluded: Vec<&str> = cursor["reincluded"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if reincluded.is_empty() {
        return check(
            "secret-files-cursor",
            "ok",
            "Cursor ignores .env files for its Agent by default and .cursorignore does not take them back out (user-level ignore settings not inspected); terminal commands and MCP tools are outside Cursor's ignore list, where Craft's rule refuses the reads its hook sees",
        );
    }
    report.next.push(format!(
        "Optional, for secret files in Cursor: remove {} from .cursorignore so Cursor ignores .env files again; Craft does not write it",
        reincluded.join(", ")
    ));
    check(
        "secret-files-cursor",
        "off",
        format!(
            "only Craft's hook guards .env files in Cursor, a guardrail: .cursorignore takes them back out of what Cursor ignores ({})",
            reincluded.join(", ")
        ),
    )
}

/// A host's hook runs that gave no answer in the retained telemetry, as a `problem` check:
/// a hook that stays silent because it could not read its input or failed is counted, not
/// taken for one with nothing to say. `None` when every run answered.
fn unanswered(telemetry: &Value, host: &str) -> Option<Value> {
    let row = telemetry["unanswered"]
        .as_array()?
        .iter()
        .find(|row| row["host"] == host)?;
    let count = |field: &str| row[field].as_u64().unwrap_or(0);
    let (unread, failed) = (count("unread"), count("failed"));
    if unread + failed == 0 {
        return None;
    }
    let mut parts = Vec::new();
    if unread > 0 {
        parts.push(format!(
            "{unread} with input not read (too large, unreadable or not JSON)"
        ));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    let since = telemetry["window"]["first"]
        .as_str()
        .map_or(String::new(), |first| format!(" since {first}"));
    Some(check(
        "answers",
        "problem",
        format!(
            "{} hook run{} gave no answer{since}: {}; last {} at {}",
            unread + failed,
            if unread + failed == 1 { "" } else { "s" },
            parts.join(", "),
            row["lifecycle"].as_str().unwrap_or("event"),
            row["at"].as_str().unwrap_or("?"),
        ),
    ))
}

/// What became of each host session's last resume after a compaction, from the hook events
/// that recorded one (`{host, session, state, lifecycle, at}`): per host the sessions whose
/// resume was delivered, still waits, or had nothing to restate, and the last delivery.
pub fn resumes(rows: &[Value]) -> Value {
    let mut hosts: Vec<Value> = Vec::new();
    for row in rows {
        let Some(host) = row["host"].as_str() else {
            continue;
        };
        let index = hosts
            .iter()
            .position(|seen| seen["host"] == host)
            .unwrap_or_else(|| {
                hosts.push(json!({"host": host, "delivered": 0, "pending": 0, "nothing": 0}));
                hosts.len() - 1
            });
        let entry = &mut hosts[index];
        let field = match row["state"].as_str() {
            Some("delivered") => "delivered",
            Some("nothing") => "nothing",
            _ => "pending",
        };
        entry[field] = json!(entry[field].as_u64().unwrap_or(0) + 1);
        let at = row["at"].as_str().unwrap_or_default();
        if field == "delivered" && entry["last"]["at"].as_str().is_none_or(|seen| seen < at) {
            let lifecycle = row["lifecycle"].as_str().unwrap_or_default();
            let event = crate::session::restore::event_name(host, lifecycle)
                .unwrap_or_else(|| lifecycle.to_owned());
            entry["last"] = json!({"event": event, "at": at});
        }
    }
    json!(hosts)
}

/// Whether a compaction's resume reaches the model on `host`: unknown where the host reports
/// no compaction to hooks; otherwise what the recorded sessions show, if any.
fn resume_check(telemetry: &Value, host: &str) -> Option<Value> {
    use crate::session::restore;
    if !restore::observable(host) {
        return Some(check(
            "resume",
            "unknown",
            format!(
                "{host} reports no compaction to hooks: Craft cannot restate the task after one"
            ),
        ));
    }
    let row = telemetry["resumes"]
        .as_array()?
        .iter()
        .find(|row| row["host"] == host)?;
    let count = |field: &str| row[field].as_u64().unwrap_or(0);
    let (delivered, pending, nothing) = (count("delivered"), count("pending"), count("nothing"));
    let sessions = delivered + pending + nothing;
    let mut parts = vec![format!("{delivered} delivered")];
    if pending > 0 {
        let carriers = restore::carriers(host).join(" or ");
        parts.push(format!(
            "{pending} not delivered yet (it goes with the next {carriers})"
        ));
    }
    if nothing > 0 {
        parts.push(format!("{nothing} with nothing to restate"));
    }
    let last = row["last"]["event"]
        .as_str()
        .map_or(String::new(), |event| {
            format!(
                "; last delivered by {event} at {}",
                row["last"]["at"].as_str().unwrap_or("?")
            )
        });
    Some(check(
        "resume",
        if pending > 0 { "unknown" } else { "ok" },
        format!(
            "after compaction in {sessions} session{}: {}{last}",
            if sessions == 1 { "" } else { "s" },
            parts.join(", ")
        ),
    ))
}

/// The doctor report over observed facts: `{formatVersion, readOnly, project, craftVersion,
/// hosts, configuration, blocking, next, unknown}`.
/// The update command for each enabled Claude or Codex package installed at a version older
/// than the `craft` running this check: the host runs what it installed, not this build. A
/// development build, whose version is not a release number, compares with nothing.
fn behind(hosts: &[Value], craft: &Value) -> Vec<String> {
    let Some(craft) = craft.as_str().filter(|v| {
        v.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    }) else {
        return Vec::new();
    };
    let mut next = Vec::new();
    for host in hosts {
        let name = host["host"].as_str().unwrap_or_default();
        for found in host["packages"].as_array().into_iter().flatten() {
            let (Some(id), Some(version)) = (found["id"].as_str(), found["version"].as_str())
            else {
                continue;
            };
            if found["status"] == "off" || !version_order(version, craft).is_lt() {
                continue;
            }
            let market = id.split_once('@').map_or("<marketplace>", |(_, m)| m);
            let update = match name {
                "claude" => format!(
                    "`claude plugin marketplace update {market}`, then `claude plugin update {id}`"
                ),
                "codex" => format!("`codex plugin marketplace upgrade {market}`"),
                _ => continue,
            };
            next.push(format!(
                "{id} is installed at {version}, older than this craft {craft}: the host runs {version}. To update it: {update}"
            ));
        }
    }
    next
}

fn kib(bytes: u64) -> String {
    format!("{} KiB", bytes.div_ceil(1024))
}

/// How much telemetry history this project keeps, and what retention already dropped.
fn history(telemetry: &Value) -> Option<Value> {
    let retained = telemetry.get("retained")?;
    let summaries = &retained["summaries"];
    let log = format!(
        "event log {} of {}",
        kib(retained["logBytes"].as_u64().unwrap_or(0)),
        kib(retained["logMaxBytes"].as_u64().unwrap_or(0))
    );
    if let Some(error) = summaries["error"].as_str() {
        return Some(check(
            "telemetry-history",
            "problem",
            format!(
                "{log}; session summaries unreadable ({error}): run `craft telemetry-forget --summaries` to start them over"
            ),
        ));
    }
    let policy = &summaries["policy"];
    let mut detail = format!(
        "{log}; {} session summaries, {} of {}, kept {} days or {} entries",
        summaries["entries"].as_u64().unwrap_or(0),
        kib(summaries["bytes"].as_u64().unwrap_or(0)),
        kib(policy["maxBytes"].as_u64().unwrap_or(0)),
        policy["days"].as_u64().unwrap_or(0),
        policy["entries"].as_u64().unwrap_or(0),
    );
    if let Some(oldest) = summaries["oldest"].as_str() {
        detail.push_str(&format!(", from {}", &oldest[..10.min(oldest.len())]));
    }
    let evicted = summaries["evicted"]["entries"].as_u64().unwrap_or(0);
    if let Some(through) = summaries["evicted"]["through"].as_str() {
        detail.push_str(&format!(
            "; history through {} is gone ({evicted} summaries dropped)",
            &through[..10.min(through.len())]
        ));
    }
    Some(check("telemetry-history", "ok", detail))
}

pub fn report(facts: &Value) -> Value {
    let seen = facts["telemetry"]["lastSeen"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let telemetry = &facts["telemetry"];
    let mut state = Report {
        blocking: false,
        next: Vec::new(),
    };
    let mut hosts = vec![
        claude(
            &facts["claude"],
            &facts["project"],
            &seen,
            telemetry,
            &mut state,
        ),
        codex(&facts["codex"], &seen, telemetry, &mut state),
    ];
    for found in facts["overlays"].as_array().into_iter().flatten() {
        hosts.push(overlay(found, &seen, telemetry, &mut state));
    }
    for host in &mut hosts {
        let name = host["host"].as_str().unwrap_or_default().to_owned();
        if matches!(
            host["status"].as_str(),
            Some("not-installed" | "install-not-visible" | "off")
        ) {
            continue;
        }
        if let (Some(found), Some(checks)) =
            (unanswered(telemetry, &name), host["checks"].as_array_mut())
        {
            checks.push(found);
            host["status"] = json!("problem");
        }
        // Not a problem: whether a compaction's resume reached the model.
        if let (Some(found), Some(checks)) = (
            resume_check(telemetry, &name),
            host["checks"].as_array_mut(),
        ) {
            checks.push(found);
        }
    }
    state.next.extend(behind(&hosts, &facts["craftVersion"]));
    if let Some(current) = facts["currentHost"].as_str() {
        hosts.sort_by_key(|host| host["host"] != current);
    }
    let mut checks: Vec<Value> = runtime_override(&facts["runtimeOverride"], &mut state)
        .into_iter()
        .collect();
    checks.extend(configuration(facts, &hosts, &mut state));
    checks.extend(history(telemetry));
    state.next.dedup();
    json!({
        "formatVersion": 1, "readOnly": true, "project": facts["project"], "craftVersion": facts["craftVersion"],
        "currentHost": facts["currentHost"], "hosts": hosts, "configuration": checks, "blocking": state.blocking, "next": state.next,
        "unknown": [
            "whether a running host session loaded the current install (hosts keep no record on disk)",
            "whether a Codex hook's declaration still matches its approval (only the plugin content is compared)",
            "managed and command-line settings",
        ],
    })
}

#[cfg(test)]
mod tests;
