//! `craft statusline <host> --package <name> [--root <dir>] [--data task.json] [--json]
//! [--native-stdin] [--bundle root]`: one session status for a host status line.
//! Only Claude's status-line payload has a verified contract here; it supplies the session,
//! model and current context usage. Other hosts use declared data and never scrape private
//! transcripts for a token count. Valid native callbacks retain a timestamped snapshot.
use crate::Outcome;
use crate::failure::Failure;
use crate::project::absolute;
use crate::project::read_input;
use crate::telemetry::{Operation, Recorder, now_ms};
use craft_engine::session::status as session_status;
use craft_engine::{identity, values::js_length};
use craft_platform::state;
use serde_json::{Map, Value, json};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

const MAX_PAYLOAD: usize = 65_536;
const REFRESH_BYTES: usize = 1024;
const HOSTS: &str = include_str!("../../hosts/session.json");
const USAGE: &str = "usage: craft statusline <host> --package name [--root <dir>] [--data task.json] [--json] [--native-stdin] [--bundle root]";

/// The observation, display and native commands a host adapter offers for session advice.
pub fn capabilities(host: &str) -> Option<Value> {
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host session table");
    table.get(host).cloned()
}

struct Request {
    host: String,
    package: String,
    root: String,
    data: Option<String>,
    bundle: Option<String>,
    json: bool,
    native_stdin: bool,
    root_explicit: bool,
}

fn parse(args: &[String]) -> Result<Request, Failure> {
    let (host, rest) = args.split_first().ok_or(USAGE)?;
    if capabilities(host).is_none() {
        return Err(USAGE.into());
    }
    let mut request = Request {
        host: host.clone(),
        package: String::new(),
        root: ".".into(),
        data: None,
        bundle: None,
        json: false,
        native_stdin: false,
        root_explicit: false,
    };
    let mut seen = Vec::new();
    let mut rest = rest.iter();
    while let Some(flag) = rest.next() {
        if seen.contains(flag) {
            return Err(USAGE.into());
        }
        seen.push(flag.clone());
        let slot = match flag.as_str() {
            "--json" => {
                request.json = true;
                continue;
            }
            "--native-stdin" => {
                request.native_stdin = true;
                continue;
            }
            "--package" => &mut request.package,
            "--root" => {
                request.root_explicit = true;
                &mut request.root
            }
            "--data" => request.data.insert(String::new()),
            "--bundle" => request.bundle.insert(String::new()),
            _ => return Err(USAGE.into()),
        };
        match rest
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with("--"))
        {
            Some(value) => *slot = value.clone(),
            None => return Err(format!("missing {flag} value").into()),
        }
    }
    if request.package.is_empty() {
        return Err(USAGE.into());
    }
    if !request.root_explicit {
        request.root = crate::project::resolve_root(None)
            .to_string_lossy()
            .into_owned();
    }
    Ok(request)
}

/// Claude's current context occupancy: input and cache tokens, excluding output.
fn observation(payload: &Value) -> Option<Value> {
    craft_engine::session::host_context::claude_usage(
        payload,
        &craft_engine::timestamp::format(now_ms()),
    )
}

/// The payload model id when it is a bounded single-line string.
fn model(payload: &Value) -> Option<&str> {
    payload["model"]["id"].as_str().filter(|id| {
        (1..=512).contains(&js_length(id)) && !id.chars().any(|c| c < ' ' || c == '\x7f')
    })
}

/// The status-line payload, or `None` when the host sent nothing.
fn payload(stdin: &mut dyn Read, required: bool) -> Result<Option<Value>, Failure> {
    let mut bytes = Vec::new();
    stdin
        .take(MAX_PAYLOAD as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(Failure::from)?;
    if bytes.len() > MAX_PAYLOAD {
        return Err("statusline payload exceeds size limit".into());
    }
    let text = String::from_utf8_lossy(&bytes);
    if text.trim().is_empty() {
        return match required {
            true => Err("statusline payload is empty".into()),
            false => Ok(None),
        };
    }
    match serde_json::from_str::<Value>(&crate::hook::repair_surrogates(&text)) {
        Ok(payload @ Value::Object(_)) => Ok(Some(payload)),
        Ok(_) => Err("statusline payload must be a JSON object".into()),
        Err(error) => Err(format!("invalid statusline payload: {error}").into()),
    }
}

/// The declared data with the host's own observations applied over it.
fn declared(
    request: &mut Request,
    stdin: &mut dyn Read,
    interactive: bool,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let claude = request.host == "claude";
    if request.native_stdin && !claude {
        recorder.report("host", "HOST_CAPABILITY_UNAVAILABLE", Map::new(), parent);
        return Err("native usage input is unsupported by this adapter".into());
    }
    let mut data = match &request.data {
        Some(file) => read_input(recorder, parent, file)?,
        None => json!({}),
    };
    let Some(fields) = data.as_object_mut() else {
        return Err("session input must be a JSON object".into());
    };
    match fields.get("host") {
        None | Some(Value::Object(_)) => {}
        Some(Value::Null) => {
            fields.shift_remove("host");
        }
        Some(_) => return Err("session input host must be a JSON object".into()),
    }
    // A terminal sends no payload; reading it would wait for input that never comes.
    let read = claude && (request.native_stdin || (request.data.is_none() && !interactive));
    if let Some(payload) = read
        .then(|| payload(stdin, request.native_stdin))
        .transpose()?
        .flatten()
    {
        if request.data.is_some() && data.get("sessionId") != payload.get("session_id") {
            return Err("task record does not identify this native session".into());
        }
        if !request.root_explicit
            && let Some(root) = payload["cwd"]
                .as_str()
                .or_else(|| payload["workspace"]["current_dir"].as_str())
        {
            if !std::path::Path::new(root).is_absolute() {
                return Err("native project root must be absolute".into());
            }
            request.root = crate::project::project_root(std::path::Path::new(root))
                .to_string_lossy()
                .into_owned();
        }
        // Persist live observations, invalidating old occupancy when counts are unavailable. This
        // lets a subsequent `session --session` use the same facts as the native display.
        if let Some(session) = payload["session_id"].as_str() {
            let at = craft_engine::timestamp::format(now_ms());
            let event =
                craft_engine::session::host_context::decode(&request.host, &payload, session, &at)
                    .or_else(|_| {
                        craft_engine::session::host_context::unavailable(
                            &request.host,
                            session,
                            &at,
                        )
                    });
            if let Ok(event) = event
                && crate::host_context::record_event(&absolute(&request.root), session, &event)
                    .is_err()
            {
                recorder.report("host", "HOST_OBSERVATION_UNAVAILABLE", Map::new(), parent);
            }
        }
        // The host is authoritative for the session, model and usage it reports.
        let fields = data.as_object_mut().expect("checked object");
        for (field, value) in [
            ("sessionId", payload.get("session_id").cloned()),
            ("usage", observation(&payload)),
        ] {
            match value {
                Some(value) => fields.insert(field.into(), value),
                None => fields.shift_remove(field),
            };
        }
        let host = fields.entry("host").or_insert_with(|| json!({}));
        match model(&payload) {
            Some(id) => host["model"] = json!(id),
            None => {
                host.as_object_mut()
                    .expect("checked object")
                    .shift_remove("model");
            }
        }
    }
    let compaction = capabilities(&request.host).expect("parsed host")["commands"]
        .get("compact")
        .is_some();
    let mut host = Map::from_iter([("reliableCompaction".to_string(), json!(compaction))]);
    if let Some(declared) = data["host"].as_object() {
        host.extend(declared.clone());
    }
    host.insert("name".into(), json!(request.host));
    data["host"] = Value::Object(host);
    Ok(data)
}

fn bundle(request: &Request) -> Result<Vec<String>, Failure> {
    request
        .bundle
        .clone()
        .or_else(|| std::env::var(crate::PACKAGE_ROOT).ok().filter(|root| !root.is_empty()))
        .map(|root| vec![root])
        .ok_or_else(|| "statusline requires the installed package root: run it through the package's support/craft or pass --bundle".into())
}

/// `Context 150015/200000 tokens (75%) | Next: /compact`, with the host's own command names;
/// a declared working budget that the context passed is named before the next step.
fn render(status: &Value, commands: &Value) -> String {
    let usage = &status["usage"];
    let mut line = if usage["status"] == "observed" {
        let percent = (usage["usedRatio"].as_f64().unwrap_or(0.0) * 100.0 + 0.5).floor();
        format!(
            "Context {}/{} tokens ({percent}%)",
            usage["currentTokens"], usage["capacityTokens"]
        )
    } else {
        "Context usage unknown".into()
    };
    if status["budget"]["exceeded"] == true {
        line.push_str(&format!(
            " | Past {}-token budget",
            status["budget"]["budgetTokens"]
        ));
    }
    if let Some(action) = status["suggestion"]["action"].as_str() {
        let command = commands[action].as_str().unwrap_or(action);
        line.push_str(&format!(" | Next: {command}"));
        if let Some(checks) = status["suggestion"]["checks"].as_array() {
            line.push_str(&format!(
                " ({} declared check(s); inspect JSON for argv)",
                checks.len()
            ));
        }
    }
    line
}

/// The session's last recorded refresh of this host and package status line.
struct Refresh {
    file: PathBuf,
    key: String,
}

fn refresh(
    root: &Path,
    session: Option<&str>,
    request: &Request,
    status: &Value,
) -> Option<Refresh> {
    let name = format!(
        "statusline-{}.json",
        &identity(&[&request.host, &request.package])[..24]
    );
    let file = state::file(root, &name, true, Some(session?)).ok()?;
    Some(Refresh {
        file,
        key: session_status::refresh_key(status),
    })
}

/// Whether this refresh is recorded; a recorded one becomes the session's last refresh.
fn recorded(refresh: &Refresh) -> bool {
    let previous = state::read(&refresh.file, REFRESH_BYTES)
        .ok()
        .flatten()
        .unwrap_or(Value::Null);
    let now = now_ms();
    if !session_status::record_refresh(&previous, &refresh.key, now) {
        return false;
    }
    let record = json!({"formatVersion": 1, "key": refresh.key, "at": now});
    // An unwritable record only means the next refresh is recorded too.
    let _ = state::write(&refresh.file, &record, REFRESH_BYTES, false);
    true
}

fn status(
    request: &mut Request,
    stdin: &mut dyn Read,
    interactive: bool,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<(String, Option<Refresh>), Failure> {
    let data = declared(request, stdin, interactive, recorder, parent)?;
    let bundles = bundle(request)?;
    let root = absolute(&request.root);
    let mut status = crate::status::for_root(&root, &data, &bundles, recorder, parent)?;
    let refresh = refresh(&root, data["sessionId"].as_str(), request, &status);
    let capabilities = capabilities(&request.host).expect("parsed host");
    if !request.json {
        let text = format!("{}\n", render(&status, &capabilities["commands"]));
        return Ok((text, refresh));
    }
    let mut capabilities = capabilities;
    // The model limits are the bundled input to advice; the resolved values are in `usage`,
    // `budget` and `sessionHost`.
    capabilities
        .as_object_mut()
        .expect("host entry")
        .shift_remove("contextLimits");
    let fields = status.as_object_mut().expect("status object");
    if let Some(session_host) = fields.insert("host".into(), capabilities) {
        fields.insert("sessionHost".into(), session_host);
    }
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&status).expect("JSON values serialize")
    );
    Ok((text, refresh))
}

/// One status read under `host.session`. `interactive` says stdin is a terminal.
pub fn run(args: &[String], stdin: &mut dyn Read, interactive: bool) -> Outcome {
    let outcome = |exit_code, stdout: String, stderr: String, export| Outcome {
        exit_code,
        stdout,
        stderr,
        export,
    };
    if args.iter().any(|arg| arg == "--help") {
        return outcome(0, format!("{USAGE}\n"), String::new(), None);
    }
    // Telemetry follows the named project, host and package even when the arguments fail.
    let hint = |flag: &str| {
        let index = args.iter().position(|arg| arg == flag)?;
        args.get(index + 1)
            .filter(|value| !value.starts_with("--"))
            .map(String::as_str)
    };
    let host = args
        .first()
        .map(String::as_str)
        .filter(|host| capabilities(host).is_some());
    if let Err(failure) = crate::project::given_root(hint("--root")) {
        return outcome(2, String::new(), format!("{}\n", failure.message), None);
    }
    let mut recorder = Recorder::open(&absolute(hint("--root").unwrap_or(".")), None, host);
    recorder.package(hint("--package"));
    // A display refreshes often; only refreshes that report a new state are recorded.
    recorder.hold();
    let operation = recorder.start("host.session", None);
    let result = parse(args).and_then(|mut request| {
        status(&mut request, stdin, interactive, &mut recorder, &operation)
    });
    match result {
        Ok((text, refresh)) => {
            recorder.complete(operation, Map::new(), None);
            if refresh.is_some_and(|refresh| !recorded(&refresh)) {
                recorder.discard();
            }
            outcome(0, text, String::new(), recorder.finish())
        }
        Err(failure) => {
            recorder.report("host", "INVALID_INPUT", Map::new(), &operation);
            recorder.complete(operation, Map::new(), Some("INVALID_INPUT"));
            outcome(
                2,
                String::new(),
                format!("{}\n", failure.message),
                recorder.finish(),
            )
        }
    }
}

/// The `craft statusline` process: write the line, then post the telemetry export.
pub fn main(args: &[String]) -> i32 {
    let stdin = std::io::stdin();
    let interactive = stdin.is_terminal();
    let outcome = run(args, &mut stdin.lock(), interactive);
    let _ = std::io::stdout().write_all(outcome.stdout.as_bytes());
    let _ = std::io::stderr().write_all(outcome.stderr.as_bytes());
    Recorder::deliver(outcome.export);
    outcome.exit_code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advice_names_the_hosts_own_command() {
        let status = json!({"usage": {"status": "observed", "currentTokens": 85, "capacityTokens": 100, "usedRatio": 0.845},
            "suggestion": {"action": "compact"}});
        let codex = &capabilities("codex").unwrap()["commands"];
        assert_eq!(
            render(&status, codex),
            "Context 85/100 tokens (85%) | Next: /compact"
        );
        let agents = &capabilities("agents").unwrap()["commands"];
        assert_eq!(
            render(&status, agents),
            "Context 85/100 tokens (85%) | Next: compact"
        );
        let gemini = &capabilities("gemini").unwrap()["commands"];
        assert_eq!(
            render(&status, gemini),
            "Context 85/100 tokens (85%) | Next: /compress"
        );
        // `Math.round` rounds halves up.
        let half = json!({"usage": {"status": "observed", "currentTokens": 1, "capacityTokens": 200, "usedRatio": 0.005}});
        assert_eq!(render(&half, codex), "Context 1/200 tokens (1%)");
    }

    #[test]
    fn a_passed_budget_is_named_before_the_next_step() {
        let status = json!({"usage": {"status": "observed", "currentTokens": 250000, "capacityTokens": 1000000, "usedRatio": 0.25},
            "budget": {"budgetTokens": 200000, "exceeded": true}, "suggestion": {"action": "start-new-session"}});
        let claude = &capabilities("claude").unwrap()["commands"];
        assert_eq!(
            render(&status, claude),
            "Context 250000/1000000 tokens (25%) | Past 200000-token budget | Next: /clear"
        );
    }

    #[test]
    fn every_host_declares_its_context_surfaces() {
        let table: Value = serde_json::from_str(HOSTS).unwrap();
        for (host, entry) in table.as_object().unwrap() {
            let declared = |field: &str, allowed: &[&str]| {
                let value = entry[field].as_str().unwrap_or_default();
                assert!(allowed.contains(&value), "{host}.{field}: {value:?}");
            };
            declared(
                "usage",
                &["statusline", "transition-snapshot", "native-ui", "none"],
            );
            declared("nativeAutoCompact", &["documented", "unknown"]);
            // No export ships a compaction transport or a completion receipt.
            declared("control", &["none"]);
            declared("completion", &["none"]);
        }
        // Only the status-line payload is ingested; other sources stay declared, not read.
        assert_eq!(capabilities("claude").unwrap()["usage"], "statusline");
        // A documented manual command is what makes compaction advice reliable.
        let manual: Vec<&str> = table
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, entry)| entry["commands"].get("compact").is_some())
            .map(|(host, _)| host.as_str())
            .collect();
        assert_eq!(
            manual,
            ["claude", "codex", "copilot", "gemini", "gemini-extension"]
        );
    }

    #[test]
    fn bundled_context_limits_are_valid() {
        let table: Value = serde_json::from_str(HOSTS).unwrap();
        for (host, entry) in table.as_object().unwrap() {
            if let Some(limits) = entry.get("contextLimits") {
                craft_engine::contracts::validate_context_limits(limits)
                    .unwrap_or_else(|error| panic!("{host}: {error}"));
            }
        }
    }
}
