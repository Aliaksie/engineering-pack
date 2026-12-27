//! `craft <command> [options]`: argument rules, rendering and exit codes of every command an
//! installed package runs through its `support/craft` launcher.
mod options;
mod render;

use crate::Outcome;
use crate::actions::Kind;
use crate::failure::Failure;
use crate::project::{self, Settings, absolute, read_input};
use crate::review::Command as Review;
use crate::scratch::Action;
use crate::telemetry::observe;
use crate::telemetry::{Operation, Recorder, retained};
use craft_engine::session::views::{self, Reader};
use craft_engine::values::normalize_numbers;
use craft_engine::{models, routing, services, values};
use options::{Options, parse};
use render::{
    action_receipt, adopt_receipt, assign_receipt, attempt_receipt, decide_receipt,
    integrate_receipt, kept_receipt, plan_receipt, queue_receipt, receipt, release_receipt, render,
    session_view, task_receipt,
};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

type Run = fn(&Options, &mut Recorder, &Operation) -> Result<Value, Failure>;

#[derive(Clone, Copy)]
enum Handler {
    Run(Run),
    Workspace(Action),
    /// Parses its own options and writes its own usage.
    Review(crate::review::Command),
    /// Streams its own output; only `main` runs it.
    Evidence,
}

/// How a successful result is written.
#[derive(Clone, Copy)]
enum Render {
    Json,
    /// One JSON line, whatever the detail requested.
    Line,
    /// A compact receipt unless `--json` or `--verbose` asks for the full result.
    Receipt(fn(&str, &Value) -> String),
}

struct Command {
    name: &'static str,
    handler: Handler,
    /// Accounts the installed package's guidance; the launcher names its root.
    bundled: bool,
    /// Runs and answers `--help`, but the general help and the usage line leave it out: no
    /// guidance offers it and no recorded session used it.
    hidden: bool,
    render: Render,
    /// A result that still prints but exits 1: a fact the caller must act on.
    fails: Option<fn(&Value) -> bool>,
}

impl Command {
    const fn new(name: &'static str, handler: Handler) -> Self {
        Self {
            name,
            handler,
            bundled: false,
            hidden: false,
            render: Render::Json,
            fails: None,
        }
    }
    const fn run(name: &'static str, run: Run) -> Self {
        Self::new(name, Handler::Run(run))
    }
    const fn bundled(mut self) -> Self {
        self.bundled = true;
        self
    }
    const fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
    const fn receipt(mut self, receipt: fn(&str, &Value) -> String) -> Self {
        self.render = Render::Receipt(receipt);
        self
    }
    const fn fails_when(mut self, fails: fn(&Value) -> bool) -> Self {
        self.fails = Some(fails);
        self
    }
}

/// Every `craft <command>`, in the order the general help lists them.
const COMMANDS: &[Command] = &[
    Command::run("host-setup", host_setup),
    Command::run("permissions", permission_suggestions),
    Command::run("host-observe", host_observe),
    Command::new("workspace-open", Handler::Workspace(Action::Open)),
    Command::new("workspace-write", Handler::Workspace(Action::Write)),
    Command::new("workspace-promote", Handler::Workspace(Action::Promote)),
    Command::new("workspace-release", Handler::Workspace(Action::Release)),
    Command::new("workspace-clean", Handler::Workspace(Action::Maintain)).hidden(),
    Command::run("state-clean", state_clean),
    Command::run("grounded-context", grounded_context).hidden(),
    Command::run("worker-status", worker_status).hidden(),
    Command::run("task-feature", |o, r, p| task_features(true, o, r, p)),
    Command::run("task-features", |o, r, p| task_features(false, o, r, p)),
    Command::run("telemetry-capture", telemetry_capture),
    Command::run("telemetry-forget", telemetry_forget),
    Command::run("telemetry-report", telemetry_report),
    Command::run("task-offer", |o, r, p| task_action(Kind::Offer, o, r, p))
        .bundled()
        .hidden()
        .receipt(action_receipt),
    Command::run("task-decision", |o, r, p| {
        task_action(Kind::Decision, o, r, p)
    })
    .receipt(action_receipt),
    Command::run("task-action-check", |o, r, p| {
        task_action(Kind::Check, o, r, p)
    })
    .bundled()
    .receipt(action_receipt),
    Command::run("task-start", task_start).receipt(|_, value| task_receipt(value)),
    Command::run("task-adopt", task_adopt).receipt(|_, value| adopt_receipt(value)),
    Command::run("task-decide", task_decide).receipt(|_, value| decide_receipt(value)),
    Command::run("keep-rule", keep_rule).receipt(|_, value| kept_receipt(value)),
    Command::run("task-step", task_step)
        .bundled()
        .receipt(action_receipt),
    Command::run("plan", plan_show).receipt(|_, value| plan_receipt(value)),
    Command::run("plan-create", plan_create).receipt(|_, value| plan_receipt(value)),
    Command::run("plan-update", plan_update).receipt(|_, value| plan_receipt(value)),
    Command::run("plan-envelope", plan_envelope),
    Command::run("plan-next", plan_next).receipt(|_, value| queue_receipt(value)),
    Command::run("plan-release", plan_release).receipt(|_, value| release_receipt(value)),
    Command::run("plan-assign", plan_assign).receipt(|_, value| assign_receipt(value)),
    Command::run("plan-integrate", plan_integrate).receipt(|_, value| integrate_receipt(value)),
    Command::run("settings", settings),
    Command::run("config", config).receipt(|_, value| craft_engine::layers::text(value)),
    Command::run("baseline", baseline).receipt(|_, value| crate::baseline::text(value)),
    Command::run("route", route).receipt(|_, value| {
        if value.get("explanation").is_some() {
            craft_engine::routing::explain::text(value)
        } else {
            render(value)
        }
    }),
    Command::run("ticket", ticket).receipt(|_, value| ticket_receipt(value)),
    Command::run("standards", standards),
    Command::run("anchors", anchors),
    Command::run("check", check)
        .receipt(|_, value| {
            if value.get("hook").is_some() || value.get("ciSnippet").is_some() {
                craft_engine::checks::gates::text(value)
            } else {
                craft_engine::checks::text(value)
            }
        })
        .fails_when(|value| value["result"] == "failed"),
    Command::run("doctor", |options, _, _| {
        crate::doctor::run(
            &root(options),
            crate::doctor::Writes {
                deny_secret_files: options.values.contains_key("deny-secret-files"),
                fail_closed: options.values.contains_key("fail-closed"),
            },
            !options.values.contains_key("offline"),
            options.get("host"),
        )
    })
    .receipt(|_, value| crate::doctor::text(value))
    .fails_when(|value| value["blocking"] == true),
    Command::run("context-report", context_report).bundled(),
    Command::run("session", session_status)
        .bundled()
        .receipt(|_, value| session_view(value)),
    Command::run("report", |options, _, _| {
        crate::ledger::report(
            &root(options),
            options.get("since"),
            crate::telemetry::now_ms(),
        )
    })
    .receipt(|_, value| craft_engine::session::ledger::text(value)),
    Command::run("session-advice", session_status)
        .bundled()
        .receipt(|_, value| session_view(value)),
    Command::run("session-attempt", session_attempt)
        .hidden()
        .receipt(|_, value| attempt_receipt(value)),
    Command::run("model-advice", model_advice).hidden(),
    Command::run("search-read", search_read).hidden(),
    Command::run("lookup", lookup),
    Command {
        render: Render::Line,
        ..Command::run("locate", locate)
    },
    Command::run("prepare-services", prepare_services),
    Command::run("service-setup", service_setup)
        .receipt(|_, value| crate::service_setup::text(value)),
    Command::run("operation", plan_operation),
    Command::run("checkpoint-save", checkpoint_save)
        .hidden()
        .receipt(|_, value| receipt(value)),
    Command::run("checkpoint-read", checkpoint_read).hidden(),
    Command::new("review-prepare", Handler::Review(Review::Prepare)),
    Command::new("review-input", Handler::Review(Review::Input)),
    Command::new("review-findings", Handler::Review(Review::Findings)),
    Command::new("review-check", Handler::Review(Review::Check)),
    Command::new("review-publication", Handler::Review(Review::Publication)),
    Command::new("review-followup", Handler::Review(Review::Followup)),
    Command::run("acceptance-view", acceptance_view),
    Command::run("acceptance-import", acceptance_import)
        .receipt(|_, value| crate::acceptance_import::text(value)),
    Command::new("project-evidence", Handler::Evidence),
];

fn command(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.name == name)
}

/// The commands the general help and the usage line name.
fn listed() -> Vec<&'static str> {
    COMMANDS
        .iter()
        .filter(|command| !command.hidden)
        .map(|command| command.name)
        .collect()
}

/// The project a command works on; see [`crate::project::resolve_root`].
fn root(options: &Options) -> PathBuf {
    crate::project::resolve_root(options.get("root"))
}

fn setup_bundle(options: &Options) -> Result<PathBuf, Failure> {
    let bundles = strings(options, "bundle");
    match bundles.as_slice() {
        [bundle] => Ok(absolute(bundle)),
        [] => std::env::var(crate::PACKAGE_ROOT)
            .ok()
            .filter(|s| !s.is_empty())
            .map(|s| absolute(&s))
            .ok_or_else(|| {
                "setup requires the installed launcher or one --bundle package-root".into()
            }),
        _ => Err("setup requires exactly one installed package root".into()),
    }
}

fn host_setup(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    let mut report = crate::setup::run(
        &root(options),
        options.get("host").ok_or("host-setup requires --host")?,
        options
            .get("package")
            .ok_or("host-setup requires --package")?,
        &setup_bundle(options)?,
        options.values.contains_key("apply"),
    )?;
    report["configuration"][0]["effective"] = settings["efficiency"]["context"].clone();
    if let Some(session) = options.get("session") {
        match crate::host_context::read(&root(options), session) {
            Ok(mut saved) if saved["host"] == report["host"] => {
                saved.as_object_mut().unwrap().remove("lastEvent");
                report["observation"] = saved;
            }
            Ok(_) => {}
            Err(error) => report["observationDiagnostic"] = json!(error.message),
        }
    }
    Ok(report)
}

fn permission_suggestions(
    options: &Options,
    _: &mut Recorder,
    _: &Operation,
) -> Result<Value, Failure> {
    if options.values.contains_key("apply") {
        return Err(
            "permissions prints suggestions only; review and apply host rules yourself".into(),
        );
    }
    crate::setup::permissions(
        options.get("host").ok_or("permissions requires --host")?,
        &setup_bundle(options)?,
    )
}

fn host_observe(
    options: &Options,
    recorder: &mut Recorder,
    operation: &Operation,
) -> Result<Value, Failure> {
    let payload = read_input(
        recorder,
        operation,
        options
            .get("data")
            .ok_or("host-observe requires --data native-event.json")?,
    )?;
    crate::host_context::record(
        &root(options),
        options.get("host").ok_or("host-observe requires --host")?,
        options
            .get("session")
            .ok_or("host-observe requires --session")?,
        &payload,
        options
            .get("observed-at")
            .ok_or("host-observe requires --observed-at transport-receive-time")?,
    )
}

fn grounded_context(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let Some(file) = options.get("data") else {
        return Err("grounded-context requires --data input.json".into());
    };
    let data = read_input(recorder, parent, file)?;
    crate::grounding::run(
        &root(options),
        &data,
        options.get("preferences").map(Path::new),
        recorder,
        parent,
    )
}

fn loaded(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let preferences = options.get("preferences").map(Path::new);
    project::loaded(recorder, parent, &root(options), preferences)
}

fn plan_operation(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    let mut params = match options.get("params") {
        Some(text) => {
            serde_json::from_str(text).map_err(|e| format!("invalid --params JSON: {e}"))?
        }
        None => json!({}),
    };
    values::normalize_numbers(&mut params);
    let name = options.get("operation");
    let summary = Map::from_iter(name.map(|name| ("operation".to_string(), json!(name))));
    observe(
        recorder,
        "integration.planned",
        parent,
        "INTEGRATION_UNAVAILABLE",
        summary,
        |recorder, operation| {
            let name = name.ok_or("operation requires --operation <name>")?;
            match options.get("response") {
                Some(_) if options.get("params").is_some() => {
                    Err("--response translates what a read returned; it takes no --params".into())
                }
                Some(file) => {
                    let response = project::read_input(recorder, operation, file)?;
                    Ok(services::translate(&settings, name, &response)?)
                }
                None => Ok(services::plan(&settings, name, &params)?),
            }
        },
    )
}

fn prepare_services(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    let commands = options.values.get("available-command");
    let tools = options.values.get("available-mcp-tool");
    crate::integration::prepared(&settings, commands, tools, recorder, parent)
}

fn service_setup(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    crate::service_setup::run(
        &root(options),
        &settings,
        options.values.get("available-mcp-tool"),
        options.values.contains_key("apply"),
    )
}

/// How the after-search hook reads each shell command of `--data <commands.json>`, a JSON array
/// of strings, for replaying recorded sessions; `--powershell` reads them as PowerShell.
fn search_read(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let file = options
        .get("data")
        .ok_or("search-read requires --data <commands.json>")?;
    let commands = read_input(recorder, parent, file)?;
    let commands = commands
        .as_array()
        .filter(|list| list.iter().all(Value::is_string))
        .ok_or("search-read --data must hold a JSON array of command strings")?;
    let powershell = options.get("powershell").is_some();
    Ok(json!(
        commands
            .iter()
            .map(|command| craft_engine::delivery::answer::reading(
                command.as_str().unwrap_or_default(),
                powershell
            ))
            .collect::<Vec<_>>()
    ))
}

fn model_advice(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let file = options
        .get("data")
        .ok_or("model-advice requires --data <request.json>")?;
    let request = read_input(recorder, parent, file)?;
    let settings = loaded(options, recorder, parent)?;
    let operation = recorder.start("model.advice", Some(parent));
    let result = models::advise(&settings, &request);
    let (attributes, failure) = match &result {
        Ok(advice) => {
            if advice["decision"] == "unavailable" {
                recorder.report("model", "MODEL_ADVICE_UNAVAILABLE", Map::new(), &operation);
            }
            let class = advice
                .get("capabilityClass")
                .or_else(|| request.get("capabilityClass"));
            let mut attributes =
                Map::from_iter([("decision".to_string(), advice["decision"].clone())]);
            if let Some(class) = class {
                attributes.insert("capabilityClass".into(), class.clone());
            }
            (attributes, None)
        }
        Err(_) => (Map::new(), Some("OPERATION_FAILED")),
    };
    recorder.complete(operation, attributes, failure);
    Ok(result?)
}

fn lookup(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    let files = options
        .values
        .get("file")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    Ok(routing::lookup(&settings, files, options.get("module"))?)
}

fn strings(options: &Options, name: &str) -> Vec<String> {
    options
        .values
        .get(name)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect()
}

fn route_request<'a>(
    options: &'a Options,
    files: &'a [Value],
    risks: &'a [String],
) -> routing::Request<'a> {
    routing::Request {
        intent: options.get("intent"),
        files,
        risks,
        host: options.get("host").unwrap_or("agents"),
        delegate: options.values.contains_key("delegate"),
        task: options.get("task"),
        verification_mode: options.get("verification-mode"),
        artifact: options.get("artifact"),
        packages: None,
    }
}

fn files(options: &Options) -> &[Value] {
    options
        .values
        .get("file")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

/// The explicit `--task`, else the session's bound task. Advisory commands continue
/// without a task when the binding cannot be read.
fn advisory_task(options: &Options, recorder: &mut Recorder, parent: &Operation) -> Option<String> {
    if let Some(task) = options.get("task").filter(|t| !t.is_empty()) {
        return Some(task.to_string());
    }
    let session = options.get("session").filter(|s| !s.is_empty())?;
    match crate::session::active_task(&root(options), Some(session)) {
        Ok(task) => task,
        Err(_) => {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), parent);
            None
        }
    }
}

/// Count `values` for the session's task, if both are known; a failure becomes
/// `activityDiagnostic` on `result`.
fn count_activity(
    options: &Options,
    task: Option<&str>,
    values: Map<String, Value>,
    result: &mut Value,
    recorder: &mut Recorder,
    parent: &Operation,
) {
    let session = options.get("session").filter(|s| !s.is_empty());
    let (Some(session), Some(task)) = (session, task) else {
        return;
    };
    if let Some(warning) =
        crate::session::add_activity(&root(options), session, task, &values, recorder, parent)
    {
        result["activityDiagnostic"] = json!(warning);
    }
}

/// The project's declared checks for the changed files, run at `--stage` (default `commit`).
/// A check that does not pass fails the command.
/// `--install-hook` and `--ci-snippet` set up the same checks at Git's and CI's gates.
fn check(options: &Options, recorder: &mut Recorder, parent: &Operation) -> Result<Value, Failure> {
    let gate = options.values.contains_key("install-hook") || options.get("ci-snippet").is_some();
    if gate {
        if let Some(name) = ["stage", "base", "file", "all", "session"]
            .iter()
            .find(|name| options.values.contains_key(**name))
        {
            return Err(format!("--install-hook and --ci-snippet take no --{name}").into());
        }
        // Read for its validation: a configuration Craft cannot use stops the setup too.
        loaded(options, recorder, parent)?;
        return match options.get("ci-snippet") {
            Some(_) if options.values.contains_key("install-hook") => {
                Err("--install-hook takes no --ci-snippet".into())
            }
            Some(_) if options.values.contains_key("apply") => {
                Err("--ci-snippet prints the job; it takes no --apply".into())
            }
            Some(provider) => crate::checks::gates::ci_snippet(&root(options), provider),
            None => crate::checks::gates::install_hook(
                &root(options),
                options.values.contains_key("apply"),
            ),
        };
    }
    if options.values.contains_key("apply") {
        return Err("check takes --apply only with --install-hook".into());
    }
    let settings = loaded(options, recorder, parent)?;
    let (root, preferences) = (root(options), options.get("preferences").map(Path::new));
    // A linked worktree may take the main checkout's declaration, as its commit gate does.
    let settings = crate::checks::followed(&root, settings, |main| {
        project::loaded(recorder, parent, main, preferences)
    })?;
    crate::checks::run(
        &root,
        &settings,
        &crate::checks::Request {
            stage: options
                .get("stage")
                .unwrap_or(craft_engine::checks::DEFAULT_STAGE),
            files: files(options),
            all: options.values.contains_key("all"),
            base: options.get("base").filter(|b| !b.is_empty()),
            session: options.get("session").filter(|s| !s.is_empty()),
        },
    )
}

/// The project's declared standards, or the anchor checks for written files and a commit
/// message: the same checks the hooks run, for a Git hook or CI. Unmet standards fail.
fn standards(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    use craft_engine::standards;
    let settings = loaded(options, recorder, parent)?;
    let root = root(options);
    let message = options.get("commit-message");
    if options.values.contains_key("propose") {
        if !files(options).is_empty() || message.is_some() {
            return Err("--propose takes no --file or --commit-message".into());
        }
        // Compared with what the layers declare, not with what the scan itself put in effect.
        let declared = crate::project::declared_settings(&root)?;
        return crate::conventions::proposed(&root, &declared, false);
    }
    if files(options).is_empty() && message.is_none() {
        let declared = settings["standards"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let listed: Vec<Value> = declared
            .iter()
            .map(|standard| {
                let mut entry = standard.clone();
                entry["level"] = json!(standards::level(&settings, standard));
                if let Some(anchor) = standard["anchor"]
                    .as_str()
                    .and_then(|name| craft_engine::anchors::resolve(&settings, name))
                {
                    entry["anchorSource"] = json!(anchor.source.label());
                }
                entry
            })
            .collect();
        return Ok(json!({"standards": listed, "checks": standards::checks_enabled(&settings)}));
    }
    let bytes = |path: &Path| -> Result<Vec<u8>, Failure> {
        std::fs::read(path)
            .map_err(|error| Failure::from(format!("cannot read {}: {error}", path.display())))
    };
    let read = |path: &Path| -> Result<String, Failure> {
        Ok(String::from_utf8_lossy(&bytes(path)?).into_owned())
    };
    let mut checked = Vec::new();
    let mut unmet = Vec::new();
    for file in files(options) {
        let file = craft_engine::contracts::relative_file(file)?;
        let checks = standards::file_checks(&settings, &file);
        let imports = standards::import_checks(&settings, &file);
        if checks.is_empty() && imports.is_empty() {
            continue;
        }
        let names = checks.iter().chain(&imports).map(|check| check.standard);
        checked.push(json!({"file": file, "standards": names.collect::<Vec<_>>()}));
        let source = bytes(&root.join(&file))?;
        let mut verdicts = if checks.is_empty() {
            Vec::new()
        } else {
            standards::verdicts(&checks, &String::from_utf8_lossy(&source), Some(&file))
        };
        verdicts.extend(crate::dependencies::verdicts(
            &root, &settings, &file, &source,
        ));
        for mut verdict in verdicts {
            verdict["file"] = json!(file);
            unmet.push(verdict);
        }
    }
    if let Some(message) = message {
        let checks = standards::commit_checks(&settings);
        if !checks.is_empty() {
            // Git passes the message file with comment lines; they are not part of the message.
            let text: Vec<String> = read(&absolute(message))?
                .lines()
                .filter(|line| !line.starts_with('#'))
                .map(str::to_string)
                .collect();
            checked.push(json!({"commitMessage": message, "standards": checks.iter().map(|check| check.standard).collect::<Vec<_>>()}));
            for mut verdict in standards::verdicts(&checks, text.join("\n").trim(), None) {
                verdict["commitMessage"] = json!(message);
                unmet.push(verdict);
            }
        }
    }
    if !unmet.is_empty() {
        return Err(format!("standards not met: {}", Value::Array(unmet)).into());
    }
    Ok(json!({"checked": checked, "unmet": []}))
}

/// The anchors the project can name, or a search over every source.
fn anchors(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    Ok(craft_engine::anchors::list(
        &settings,
        options.get("search"),
    ))
}

fn ticket(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    let (labels, paths, affects) = (
        strings(options, "label"),
        strings(options, "path"),
        strings(options, "affects"),
    );
    let request = crate::ticket::Request {
        ticket: options.get("ticket").unwrap_or_default(),
        work: options.get("work"),
        criteria: options.get("criteria"),
        questions: options.get("questions"),
        labels: &labels,
        paths: &paths,
        affects: &affects,
        host: options.get("host"),
        session: options.get("session").filter(|s| !s.is_empty()),
        accept: options.get("accept"),
        approve: options.values.contains_key("approve"),
        proceed: options.values.contains_key("proceed"),
        stop: options.values.contains_key("stop"),
        reason: options.get("reason"),
        review: options.get("review"),
        commit: options.get("commit"),
        issue: match options.get("issue-data") {
            Some(file) => Some(project::read_input(recorder, parent, file)?),
            None => None,
        },
    };
    let mut root = root(options);
    if let (None, Some(session)) = (options.get("root"), request.session) {
        root = crate::ticket::session_root(root, session);
    }
    crate::ticket::run(&root, &settings, &request)
}

/// The user's line and the agent's next step, or the recorded choice.
fn ticket_receipt(value: &Value) -> String {
    let text = |field: &str| value[field].as_str().unwrap_or_default();
    let linked = issue_line(&value["issue"]).map_or(String::new(), |line| format!("{line}\n"));
    if value["linked"] == true {
        return linked;
    }
    format!("{linked}{}", ticket_lines(value, text))
}

/// `Craft: linked issue 135 "Title" (OPEN) https://…`, `None` without a linked issue.
pub(crate) fn issue_line(issue: &Value) -> Option<String> {
    let id = issue["id"]
        .as_str()
        .or_else(|| issue["reference"].as_str())?;
    let mut line = format!("Craft: linked issue {id}");
    if let Some(title) = issue["title"].as_str() {
        line.push_str(&format!(" \"{title}\""));
    }
    if let Some(status) = issue["status"].as_str() {
        line.push_str(&format!(" ({status})"));
    }
    if let Some(url) = issue["url"].as_str() {
        line.push_str(&format!(" {url}"));
    }
    Some(line)
}

fn ticket_lines<'a>(value: &'a Value, text: impl Fn(&str) -> &'a str) -> String {
    if value.get("review").is_some() {
        let what = match value["commit"].as_str() {
            Some(commit) => format!("review of {commit} recorded"),
            None => format!("{} opens without a review", text("branch")),
        };
        return format!(
            "Craft: {what} ({})\nnext: {}\n",
            text("source"),
            text("next")
        );
    }
    if let Some(proceeded) = value.get("proceeded") {
        return format!(
            "Craft: plan {} of {} carried out at revision {}; no one can answer ({})\nnext: {}\n",
            text("plan"),
            text("ticket"),
            proceeded["revision"],
            proceeded["source"].as_str().unwrap_or("?"),
            text("next")
        );
    }
    if let Some(stopped) = value.get("stopped") {
        return format!(
            "Craft: work on {} stopped: {}\nnext: {}\n",
            text("ticket"),
            stopped["reason"].as_str().unwrap_or("?"),
            text("next")
        );
    }
    if value.get("approved").is_some() {
        return format!(
            "Craft: plan {} of {} approved at revision {}\nnext: {}\n",
            text("plan"),
            text("ticket"),
            value["approved"]["revision"],
            text("next")
        );
    }
    match value.get("line") {
        Some(_) => {
            let mut lines = format!("{}\nnext: {}\n", text("line"), text("next"));
            for guidance in value["guidance"].as_array().into_iter().flatten() {
                let part = |field: &str| guidance[field].as_str().unwrap_or_default();
                lines.push_str(&format!(
                    "\nguidance {}:\n{}\n",
                    part("path"),
                    part("text").trim_end()
                ));
            }
            lines
        }
        None => format!(
            "Craft: {} delivery of {} recorded\nnext: {}\n",
            text("delivery"),
            text("ticket"),
            text("next")
        ),
    }
}

fn route(options: &Options, recorder: &mut Recorder, parent: &Operation) -> Result<Value, Failure> {
    let task = advisory_task(options, recorder, parent);
    let preferences = options.get("preferences").map(Path::new);
    let explain = options.values.contains_key("explain");
    let (settings, entries, history) = if explain {
        project::loaded_with_history(recorder, parent, &root(options), preferences)?
    } else {
        let (settings, entries) =
            project::loaded_with_entries(recorder, parent, &root(options), preferences)?;
        (settings, entries, Map::new())
    };
    let mut risks = strings(options, "risk");
    // `--prompt` routes the request text as the prompt hook reads it, with the risks it names.
    let prompt = options.get("prompt");
    let asked = match (prompt, options.get("intent")) {
        (Some(_), Some(_)) => return Err("route takes --intent or --prompt, not both".into()),
        (Some(text), None) => Some(
            craft_engine::delivery::prompt_intent(text)
                .ok_or("the prompt asks for nothing Craft routes; name the work with --intent")?,
        ),
        (None, _) => None,
    };
    if let (Some(text), Some((intent, _))) = (prompt, asked) {
        for risk in craft_engine::delivery::prompt_risks(text, intent) {
            if !risks.iter().any(|known| known == risk) {
                risks.push(risk.to_string());
            }
        }
    }
    let request = routing::Request {
        task: task.as_deref(),
        ..route_request(options, files(options), &risks)
    };
    let request = match asked {
        Some((intent, artifact)) => routing::Request {
            intent: Some(intent),
            artifact: request.artifact.or(artifact),
            ..request
        },
        None => request,
    };
    let mut plan = crate::guidance::route(&settings, &request, recorder, parent)?;
    if let Some(text) = prompt {
        plan["prompt"] = json!(text);
        // A prompt that names a skill chose its guidance, as at the prompt hook.
        if craft_engine::delivery::names_skill(text, &settings)
            && let Some(plan) = plan.as_object_mut()
        {
            plan.remove("steps");
        }
    }
    let bundles: Vec<PathBuf> = installed_bundles(options)
        .iter()
        .map(PathBuf::from)
        .collect();
    crate::guidance::locate_guidance(&mut plan, &bundles);
    if explain {
        plan["explanation"] = crate::guidance::explained(
            &settings,
            &plan,
            &root(options),
            request.host,
            &history,
            &installed_bundles(options),
        );
    }
    // A standard a project does not declare itself names the layer it came from.
    let standards = plan.get_mut("standards").and_then(Value::as_array_mut);
    for standard in standards.into_iter().flatten() {
        let layer = standard["id"]
            .as_str()
            .and_then(|id| entries["standards"][id].as_str())
            .filter(|layer| *layer != "project");
        if let Some(layer) = layer {
            standard["layer"] = json!(layer);
        }
    }
    let values = Map::from_iter([("routingDecisions".to_string(), json!(1))]);
    count_activity(
        options,
        task.as_deref(),
        values,
        &mut plan,
        recorder,
        parent,
    );
    Ok(plan)
}

/// Selected guidance accounting, counted as requested files and references for the task.
fn context_report(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let task = advisory_task(options, recorder, parent);
    let settings = loaded(options, recorder, parent)?;
    let risks = strings(options, "risk");
    // Guidance accounting neither delegates nor reads the task.
    let request = routing::Request {
        delegate: false,
        task: None,
        ..route_request(options, files(options), &risks)
    };
    let plan = crate::guidance::route(&settings, &request, recorder, parent)?;
    let budget = options.get("budget-bytes").map(crate::discovery::number);
    let mut report = crate::guidance::report(
        &plan,
        &installed_bundles(options),
        budget.as_ref(),
        recorder,
        parent,
    )?;
    let references = plan["references"].as_array().map_or(0, Vec::len);
    let values = Map::from_iter([
        (
            "filesRequested".to_string(),
            report["totals"]["files"].clone(),
        ),
        ("referencesRequested".to_string(), json!(references)),
    ]);
    count_activity(
        options,
        task.as_deref(),
        values,
        &mut report,
        recorder,
        parent,
    );
    Ok(report)
}

/// `locate --reach`: the walk's direction and bounds from the options.
fn reach(options: &Options, value: &str) -> Result<Value, Failure> {
    use crate::implementations::{REACH_DEPTH, REACH_NODES, REACH_STEPS};
    use craft_engine::discovery::implementations::reach::{Direction, Limits};
    let direction = match options.get("direction").unwrap_or("reverse") {
        "reverse" | "callers" => Direction::Reverse,
        "forward" | "callees" => Direction::Forward,
        other => {
            return Err(format!("--direction is forward or reverse, not {other}").into());
        }
    };
    let bound = |name: &str, default: usize, most: usize| -> Result<usize, Failure> {
        match options.get(name) {
            None => Ok(default),
            Some(text) => text
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=most).contains(n))
                .ok_or_else(|| format!("--{name} is a whole number from 1 to {most}").into()),
        }
    };
    let limits = Limits {
        depth: bound("depth", REACH_DEPTH, 16)?,
        nodes: bound("max-nodes", REACH_NODES, 2_000)?,
        steps: bound("max-steps", REACH_STEPS, 10_000)?,
    };
    crate::implementations::reach(
        &root(options),
        value,
        direction,
        limits,
        &strings(options, "path"),
        crate::question::REFRESH_MS,
    )
}

fn locate(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let task = advisory_task(options, recorder, parent);
    let session = options.get("session").filter(|s| !s.is_empty());
    if let Some(value) = options.get("reach") {
        return reach(options, value);
    }
    if let Some(value) = options.get("implementations") {
        return crate::implementations::answer(
            &root(options),
            value,
            &strings(options, "path"),
            crate::question::REFRESH_MS,
        );
    }
    let observed =
        crate::discovery::observation(&root(options), session, task.as_deref(), recorder, parent);
    if let Some((ask, value)) = craft_engine::discovery::question::ASKS
        .iter()
        .find_map(|(name, _)| options.get(name).map(|value| (*name, value)))
    {
        let mut input = json!({"ask": ask, "value": value, "paths": strings(options, "path")});
        if let Some(limit) = options.get("max-matches") {
            input["limit"] = crate::discovery::number(limit);
        }
        if let Some(after) = options.get("after") {
            input["after"] = json!(after);
        }
        return crate::question::answer(
            &root(options),
            &input,
            crate::question::REFRESH_MS,
            &mut crate::question::Lookups::default(),
            crate::question::Literal::Whole,
            |request| {
                crate::discovery::run(
                    request,
                    crate::discovery::Context {
                        root: &root(options),
                        session,
                        task: task.as_deref(),
                        preferences: options.get("preferences").map(Path::new),
                        observed: &observed,
                    },
                    recorder,
                    parent,
                )
            },
        );
    }
    let request = match options.get("data") {
        Some(file) => read_input(recorder, parent, file)?,
        None => {
            let mut request =
                json!({"terms":strings(options,"term"),"paths":strings(options,"path")});
            for (flag, field) in [
                ("max-files", "maxFiles"),
                ("max-matches", "maxMatches"),
                ("max-bytes", "maxBytes"),
                ("max-output-bytes", "maxOutputBytes"),
            ] {
                if let Some(value) = options.get(flag) {
                    request[field] = crate::discovery::number(value);
                }
            }
            request
        }
    };
    crate::discovery::run(
        &request,
        crate::discovery::Context {
            root: &root(options),
            session,
            task: task.as_deref(),
            preferences: options.get("preferences").map(Path::new),
            observed: &observed,
        },
        recorder,
        parent,
    )
}

/// The task a checkpoint describes: explicit, from the handoff, or the active binding.
fn checkpoint_save(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let root = root(options);
    let mut metadata = match options.get("data") {
        Some(file) => read_input(recorder, parent, file)?,
        None => json!({}),
    };
    let session = options.get("session").filter(|s| !s.is_empty());
    let mut task = options
        .get("task")
        .map(|t| json!(t))
        .or_else(|| metadata.get("taskId").filter(|t| !t.is_null()).cloned())
        .filter(|t| t.as_str() != Some(""));
    if task.is_none() && session.is_some() {
        match crate::session::active_task(&root, session) {
            Ok(active) => task = active.map(Value::String),
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), parent),
        }
    }
    if let Some(map) = metadata.as_object_mut() {
        if let Some(repositories) = options.values.get("repository") {
            map.insert("repositories".into(), repositories.clone());
        }
        if let Some(task) = &task {
            map.insert("taskId".into(), task.clone());
        }
    }
    let name = options.get("session").unwrap_or("manual");
    let mut saved = crate::checkpoint::save(&root, name, &metadata, None, recorder, parent)?;
    if let (Some(session), Some(task)) = (session, task.as_ref().and_then(Value::as_str)) {
        let values = Map::from_iter([("checkpoints".to_string(), json!(1))]);
        if let Some(warning) =
            crate::session::add_activity(&root, session, task, &values, recorder, parent)
        {
            saved["activityDiagnostic"] = json!(warning);
        }
    }
    Ok(saved)
}

/// A local attempt receipt for the explicit or bound task; nothing is retried or executed.
fn session_attempt(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let root = root(options);
    let session = options.get("session").filter(|s| !s.is_empty());
    let mut task = options
        .get("task")
        .filter(|t| !t.is_empty())
        .map(str::to_string);
    if task.is_none() && session.is_some() {
        task = crate::session::active_task(&root, session)?;
    }
    let (Some(file), Some(session), Some(task)) =
        (options.get("data").filter(|d| !d.is_empty()), session, task)
    else {
        return Err("session-attempt requires --session, --task and --data".into());
    };
    let attempt = read_input(recorder, parent, file)?;
    let operation = recorder.start("attempt.recorded", Some(parent));
    let result = loaded(options, recorder, &operation).and_then(|settings| {
        crate::session::record_attempt(
            &root, session, &task, &attempt, &settings, recorder, &operation,
        )
    });
    let (attributes, failure) = match &result {
        Ok(state) => (
            Map::from_iter([
                (
                    "recordedAttempts".to_string(),
                    state["activity"]["operationsAttempted"].clone(),
                ),
                ("reason".to_string(), json!("recorded")),
            ]),
            None,
        ),
        Err(error) => (Map::new(), Some(error.code("VALIDATION_FAILED"))),
    };
    recorder.complete(operation, attributes, failure);
    let state = result?;
    Ok(json!({
        "recorded": state["attempts"].as_array().and_then(|a| a.last()),
        "authorization": "local receipt only; no retry, model switch or command was executed",
    }))
}

/// Bind, route and snapshot one task; `--file`, `--risk`, `--stage` and `--repository` rescope
/// a repeated start, and omitted ones keep the saved values.
fn task_start(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let given = |name: &str| options.get(name).filter(|value| !value.is_empty());
    if options.values.contains_key("ready") {
        return ready_start(options, recorder, parent);
    }
    let (Some(session), Some(task)) = (given("session"), given("task")) else {
        return Err("task-start requires --session, --task and --goal (or --plan)".into());
    };
    // A plan task supplies its goal and, unless given here, its files and repositories.
    let planned = match given("plan") {
        Some(plan) => Some(crate::plan::task(&root(options), plan, task)?),
        None if options.values.contains_key("take-over") => {
            return Err("--take-over requires --plan".into());
        }
        None => None,
    };
    let goal = match (given("goal"), &planned) {
        (Some(goal), Some(planned)) if planned["goal"] != goal => {
            return Err(format!("task {task} of the plan has the goal {}", planned["goal"]).into());
        }
        (Some(goal), _) => goal.to_string(),
        (None, Some(planned)) => planned["goal"].as_str().unwrap_or_default().to_string(),
        (None, None) => {
            return Err("task-start requires --session, --task and --goal (or --plan)".into());
        }
    };
    let mut start = Map::from_iter([("goal".to_string(), json!(goal))]);
    if let Some(planned) = &planned {
        if let Some(files) = planned["files"].as_array().filter(|f| !f.is_empty()) {
            start.insert("files".into(), json!(files));
        }
        if let Some(repositories) = planned.get("repositories") {
            start.insert("repositories".into(), repositories.clone());
        }
        // A task in worktrees works there: its worktree folders are its repositories.
        if let Some(work) = planned.get("work") {
            start.insert("repositories".into(), crate::delegation::scopes(work));
        }
    }
    // An explicit --contract replaces the contract file the plan task names.
    let planned_contract = planned
        .as_ref()
        .and_then(|p| p["contract"].as_str())
        .map(|file| root(options).join(file).to_string_lossy().into_owned());
    if let Some(file) = given("contract").map(str::to_string).or(planned_contract) {
        start.insert(
            "engineeringContract".into(),
            read_input(recorder, parent, &file)?,
        );
    }
    if let Some(repositories) = options.values.get("repository") {
        start.insert("repositories".into(), repositories.clone());
    }
    if let Some(risks) = options.values.get("risk") {
        start.insert("risks".into(), risks.clone());
    }
    if let Some(authorization) = given("review-authorization") {
        start.insert("reviewAuthorization".into(), json!(authorization));
    }
    if let Some(stage) = given("stage") {
        start.insert("stage".into(), json!(stage));
    }
    if let Some(files) = options.values.get("file") {
        start.insert("files".into(), files.clone());
    }
    craft_engine::session::identity(&json!(session), &json!(task))?;
    let settings = loaded(options, recorder, parent)?;
    let request = crate::task::Start {
        root: &root(options),
        session,
        task,
        input: start,
        host: options.get("host"),
        settings: &settings,
        plan: given("plan").map(|id| crate::task::Planned {
            id,
            take_over: options.values.contains_key("take-over"),
        }),
        issue: given("issue"),
    };
    crate::task::start(request, recorder, parent)
}

/// Times `--ready` picks again when another session claimed the picked task first.
const READY_PICKS: usize = 3;

/// `task-start --plan P --ready`: start the first ready task of the plan. The pick reads
/// the plan; the claim under the plans lock decides, so a pick another session won first
/// is followed by the next ready task.
fn ready_start(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(plan), Some(session)) = (options.get("plan"), options.get("session")) else {
        return Err("task-start --ready requires --plan and --session".into());
    };
    if ["task", "goal", "take-over"]
        .iter()
        .any(|name| options.values.contains_key(*name))
    {
        return Err(
            "task-start --ready picks the task; omit --task, --goal and --take-over".into(),
        );
    }
    let root = root(options);
    let own = crate::plan::owner(&root, session)?;
    let mut tried = Vec::new();
    loop {
        let task = crate::plan::next(&root, plan, session)?;
        if tried.contains(&task) {
            return Err(format!(
                "task {task} of plan {plan} could not be claimed; see plan-next --plan {plan}"
            )
            .into());
        }
        let mut picked = Options {
            values: options.values.clone(),
        };
        picked.values.shift_remove("ready");
        picked.values.insert("task".into(), json!(task));
        let outcome = task_start(&picked, recorder, parent);
        let holder = crate::plan::task(&root, plan, &task)?["owner"]["session"].clone();
        let lost = holder.is_string() && holder != own.as_str();
        if outcome.is_ok() || !lost || tried.len() + 1 == READY_PICKS {
            return outcome;
        }
        tried.push(task);
    }
}

/// The coordinator's view of one plan for `--session`.
fn plan_next(
    options: &Options,
    _recorder: &mut Recorder,
    _parent: &Operation,
) -> Result<Value, Failure> {
    let Some(plan) = options.get("plan") else {
        return Err("plan-next requires --plan".into());
    };
    crate::plan::queue(&root(options), plan, options.get("session"))
}

/// Return a held plan task to pending.
fn plan_release(
    options: &Options,
    _recorder: &mut Recorder,
    _parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(plan), Some(task), Some(session)) = (
        options.get("plan"),
        options.get("task"),
        options.get("session"),
    ) else {
        return Err("plan-release requires --plan, --task and --session".into());
    };
    crate::plan::release(
        &root(options),
        plan,
        task,
        session,
        options.values.contains_key("take-over"),
        options.get("reason"),
    )
}

/// Delegate a ready plan task to a worker of `--session`, in isolated worktrees unless
/// `--shared`.
fn plan_assign(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(plan), Some(task), Some(session)) = (
        options.get("plan"),
        options.get("task"),
        options.get("session"),
    ) else {
        return Err("plan-assign requires --plan, --task and --session".into());
    };
    let settings = loaded(options, recorder, parent)?;
    crate::delegation::assign(crate::delegation::Assign {
        root: &root(options),
        plan,
        task,
        session,
        shared: options.values.contains_key("shared"),
        settings: &settings,
    })
}

/// Merge a completed worktree task, or `--escalate` or `--discard` its integration.
fn plan_integrate(
    options: &Options,
    _recorder: &mut Recorder,
    _parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(plan), Some(task), Some(session)) = (
        options.get("plan"),
        options.get("task"),
        options.get("session"),
    ) else {
        return Err("plan-integrate requires --plan, --task and --session".into());
    };
    let how = match (
        options.values.contains_key("escalate"),
        options.values.contains_key("discard"),
    ) {
        (true, true) => return Err("plan-integrate takes --escalate or --discard, not both".into()),
        (true, false) => crate::delegation::Integration::Escalate(
            options
                .get("reason")
                .ok_or("plan-integrate --escalate requires --reason")?,
        ),
        (false, true) => crate::delegation::Integration::Discard,
        (false, false) => crate::delegation::Integration::Merge,
    };
    crate::delegation::integrate(&root(options), plan, task, session, how)
}

/// One plan as its Markdown view or JSON, the plans linking `--reference`, or all plans.
fn plan_show(
    options: &Options,
    _recorder: &mut Recorder,
    _parent: &Operation,
) -> Result<Value, Failure> {
    let references = strings(options, "reference");
    if references.len() > 1 {
        return Err("plan takes one --reference".into());
    }
    crate::plan::show(
        &root(options),
        options.get("plan"),
        references.first().map(String::as_str),
        options.get("session"),
    )
}

/// Create a plan from `--plan`, `--goal`, `--reference` and optional `--data` tasks.
fn plan_create(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let mut input = match options.get("data") {
        Some(file) => read_input(recorder, parent, file)?,
        None => json!({}),
    };
    if !input.is_object() {
        return Err("plan-create --data must hold an object".into());
    }
    for (name, flag) in [("id", "plan"), ("goal", "goal")] {
        if let Some(value) = options.get(flag) {
            input[name] = json!(value);
        }
    }
    let references = strings(options, "reference");
    if !references.is_empty() {
        let mut listed = input["references"].as_array().cloned().unwrap_or_default();
        for reference in &references {
            listed.push(craft_engine::plan::reference(reference)?);
        }
        input["references"] = json!(listed);
    }
    if input.get("id").is_none() || input.get("goal").is_none() {
        return Err("plan-create requires --plan and --goal".into());
    }
    crate::plan::create(&root(options), &input)
}

/// The small context of one plan task, or with `--brief` the worker brief.
fn plan_envelope(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(plan), Some(task)) = (options.get("plan"), options.get("task")) else {
        return Err("plan-envelope requires --plan and --task".into());
    };
    let settings = if options.values.contains_key("brief") {
        Some(loaded(options, recorder, parent)?)
    } else {
        None
    };
    crate::plan::envelope(&root(options), plan, task, settings.as_ref())
}

/// Apply `--data` changes to a plan still at `--expected-revision`.
fn plan_update(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(plan), Some(expected), Some(file)) = (
        options.get("plan"),
        options.get("expected-revision"),
        options.get("data"),
    ) else {
        return Err("plan-update requires --plan, --expected-revision and --data".into());
    };
    let changes = read_input(recorder, parent, file)?;
    crate::plan::update(
        &root(options),
        plan,
        expected,
        &changes,
        options.get("session"),
        options.values.contains_key("take-over"),
    )
}

/// Copy an earlier session's unfinished task into this session and bind it.
fn task_adopt(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let given = |name: &str| options.get(name).filter(|value| !value.is_empty());
    let (Some(session), Some(from)) = (given("session"), given("from")) else {
        return Err("task-adopt requires --session and --from".into());
    };
    crate::handoff::adopt(&root(options), session, from, recorder, parent)
}

/// `keep-rule`: keep a rule the user stated, drop one, or list them.
fn keep_rule(options: &Options, _: &mut Recorder, _: &Operation) -> Result<Value, Failure> {
    let (text, drop) = (options.get("text"), options.get("drop"));
    if options.values.contains_key("list") && (text.is_some() || drop.is_some()) {
        return Err("keep-rule takes --text, --drop or --list".into());
    }
    crate::kept_rules::run(&root(options), text, drop)
}

/// Record a decision on the session's bound task.
fn task_decide(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let Some(session) = options.get("session").filter(|value| !value.is_empty()) else {
        return Err("task-decide requires --session".into());
    };
    let mut input = Map::new();
    for (option, field) in [
        ("decision", "text"),
        ("why", "why"),
        ("by", "by"),
        ("supersedes", "supersedes"),
    ] {
        if let Some(value) = options.get(option) {
            input.insert(field.into(), json!(value));
        }
    }
    let rejected = strings(options, "rejected");
    if !rejected.is_empty() {
        input.insert("rejected".into(), json!(rejected));
    }
    crate::task::decide(
        &root(options),
        session,
        &Value::Object(input),
        recorder,
        parent,
    )
}

/// The explicit `--task`, else the session's bound task; binding failures are errors.
fn bound_task(options: &Options) -> Result<Option<String>, Failure> {
    if let Some(task) = options.get("task") {
        return Ok(Some(task.to_string()));
    }
    crate::session::active_task(&root(options), options.get("session"))
}

/// The explicit `--bundle` roots, else the packages installed beside this runtime: from the
/// package whose launcher started it, or the package its executable was bundled in
/// (`<package>/support/native-bin/<target>/native-bin/craft`), as a host that runs the bundled
/// executable directly does.
fn installed_bundles(options: &Options) -> Vec<String> {
    let explicit = strings(options, "bundle");
    if !explicit.is_empty() {
        return explicit;
    }
    let launched = std::env::var_os(crate::PACKAGE_ROOT)
        .filter(|root| !root.is_empty())
        .map(PathBuf::from);
    let bundled = || {
        std::env::current_exe()
            .ok()
            .and_then(|exe| std::fs::canonicalize(exe).ok())
            .and_then(|exe| exe.ancestors().nth(5).map(Path::to_path_buf))
    };
    launched
        .or_else(bundled)
        .and_then(|root| std::fs::canonicalize(root).ok())
        .and_then(|root| craft_platform::host_install::package_roots(&root))
        .unwrap_or_default()
        .iter()
        .map(|root| root.to_string_lossy().into_owned())
        .collect()
}

fn required_bundles(options: &Options, command: &str) -> Result<Vec<String>, Failure> {
    let bundles = installed_bundles(options);
    if bundles.is_empty() {
        return Err(format!(
            "{command} found no installed package beside this runtime; pass --bundle with the installed package root"
        )
        .into());
    }
    Ok(bundles)
}

/// Record one agent-declared acceptance step for the bound task.
fn task_step(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(session), Some(task)) = (options.get("session"), bound_task(options)?) else {
        return Err(
            "task-step requires --session and an explicit --task or a task-start binding".into(),
        );
    };
    let complete = options.values.get("complete") == Some(&json!(true));
    let given = |flag: &str| options.get(flag).is_some_and(|value| !value.is_empty());
    let missing: Vec<String> = [
        "target", "approach", "evidence", "outcome", "result", "next",
    ]
    .into_iter()
    .filter(|flag| !given(flag) && !(*flag == "next" && complete))
    .map(|flag| format!("--{flag}"))
    .collect();
    if !missing.is_empty() {
        let done = if missing.iter().any(|flag| flag == "--next") {
            "; a finished task takes --complete instead of --next"
        } else {
            ""
        };
        return Err(format!("task-step requires {}{done}", missing.join(", ")).into());
    }
    let mut input = Map::new();
    for (name, flag) in [
        ("stage", "stage"),
        ("target", "target"),
        ("approach", "approach"),
        ("evidence", "evidence"),
        ("outcome", "outcome"),
        ("result", "result"),
        ("nextStep", "next"),
    ] {
        if let Some(value) = options.get(flag) {
            input.insert(name.into(), json!(value));
        }
    }
    if let Some(file) = options.get("acceptance-evidence").filter(|f| !f.is_empty()) {
        input.insert(
            "acceptanceEvidence".into(),
            read_input(recorder, parent, file)?,
        );
        for (name, flag) in [
            ("expectedTaskContract", "expected-task-contract"),
            ("expectedEvidenceDigest", "expected-evidence-digest"),
        ] {
            if let Some(value) = options.get(flag) {
                input.insert(name.into(), json!(value));
            }
        }
    }
    if let Some(profile) = options.get("profile") {
        input.insert("profile".into(), json!(profile));
    }
    input.insert("complete".into(), json!(complete));
    let bundles = required_bundles(options, "task-step")?;
    let request = crate::task::Step {
        root: &root(options),
        session,
        task: &task,
        input,
        host: options.get("host"),
        bundles: &bundles,
    };
    crate::task::step(
        request,
        &mut |recorder, parent| loaded(options, recorder, parent),
        recorder,
        parent,
    )
}

/// A reader's view of an engineering contract and its evidence ledger; reads files only.
fn acceptance_view(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let usage = || {
        Failure::from(format!(
            "usage: craft {}",
            help("acceptance-view")["usage"]
                .as_str()
                .unwrap_or_default()
        ))
    };
    let mut file = |name: &str| -> Result<Option<Value>, Failure> {
        options
            .get(name)
            .map(|file| {
                let mut value = read_input(recorder, parent, file)?;
                normalize_numbers(&mut value);
                Ok(value)
            })
            .transpose()
    };
    // The change record needs no contract: the session's own records are its facts.
    if options.get("view") == Some("change") {
        let session = options.get("session").ok_or_else(usage)?;
        if ["contract", "acceptance-evidence", "probes", "focus"]
            .iter()
            .any(|name| options.get(name).is_some())
        {
            return Err(usage());
        }
        let settings = loaded(options, recorder, parent)?;
        let known = crate::change_record::Known::default();
        return crate::change_record::build(&root(options), &settings, session, known);
    }
    let probes = file("probes")?;
    let focus = file("focus")?;
    let mut seen = Seen::default();
    let (contract, evidence, current) = match options.get("session") {
        Some(session) => {
            if ["contract", "acceptance-evidence"]
                .iter()
                .any(|name| options.get(name).is_some())
            {
                return Err(
                    "acceptance-view reads the bound task with --session, or files with --contract and --acceptance-evidence, not both"
                        .into(),
                );
            }
            if options.get("current-identity").is_some() && options.get("current-kind").is_none() {
                return Err("--current-identity requires --current-kind".into());
            }
            let bound = bound_acceptance(options, session, recorder, parent)?;
            seen.blocked = bound.blocked;
            // A reader judging a deployed build names it; otherwise the task's checkout.
            let current = match options.get("current-kind") {
                Some(kind) => json!({"kind": kind, "identity": options.get("current-identity")}),
                None => {
                    seen.tests = bound.tests;
                    bound.current
                }
            };
            (bound.contract, bound.evidence, current)
        }
        None => (
            file("contract")?.ok_or_else(usage)?,
            // A file's observations were not made here: they read as the reporter's statement.
            craft_engine::session::acceptance::unvouched(
                file("acceptance-evidence")?.ok_or_else(usage)?,
            ),
            json!({
                "kind": options.get("current-kind").ok_or_else(usage)?,
                "identity": options.get("current-identity"),
            }),
        ),
    };
    // `--blockers` states what a file cannot; a bound task's own open attempts and observed
    // tests hold it whatever the flag says. A named build is not the tree the tests ran on.
    let blockers = options.values.get("blockers") == Some(&json!(true)) || seen.blocked;
    let held = craft_engine::session::acceptance::Held {
        blockers,
        tests: &seen.tests,
    };
    let view = match options.get("view").ok_or_else(usage)? {
        "qa" if focus.is_none() => views::qa(
            Some(&contract),
            Some(&evidence),
            &current,
            Some(probes.as_ref().unwrap_or(&json!([]))),
            held,
        ),
        view @ ("product" | "architecture") if probes.is_none() => views::reader(
            if view == "product" {
                Reader::Product
            } else {
                Reader::Architecture
            },
            Some(&contract),
            Some(&evidence),
            &current,
            focus.as_ref(),
            held,
        ),
        _ => return Err(usage()),
    };
    let mut view = view?;
    // A specification a criterion cites may have changed since the contract was made.
    let observed = crate::acceptance_import::observe(&root(options), &contract);
    views::mark_revised(&mut view, &observed);
    // A session's reader also sees which steps the project requires of the change were met.
    if let Some(session) = options.get("session") {
        let record = loaded(options, recorder, parent).and_then(|settings| {
            let known = crate::change_record::Known::default();
            crate::change_record::build(&root(options), &settings, session, known)
        });
        if let Ok(record) = record {
            view["changeRecord"] = record;
        }
    }
    Ok(view)
}

/// A draft contract from the specification documents and change folders named under the
/// root; `--contract` or the session's bound task is the contract it is compared with.
fn acceptance_import(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let previous = match (options.get("contract"), options.get("session")) {
        (Some(file), _) => {
            let mut value = read_input(recorder, parent, file)?;
            normalize_numbers(&mut value);
            Some(value)
        }
        (None, Some(session)) if bound_task(options)?.is_some() => {
            // Only a contract an earlier import made: a task's issue criteria are not revised.
            bound_acceptance(options, session, recorder, parent)
                .ok()
                .map(|bound| bound.contract)
                .filter(|contract| contract["derivation"]["reporter"] == "craft acceptance-import")
        }
        _ => None,
    };
    crate::acceptance_import::run(crate::acceptance_import::Request {
        root: &root(options),
        specs: &strings(options, "spec"),
        changes: &strings(options, "change"),
        previous: previous.as_ref(),
        intent: options.get("intent"),
        out: options.get("out").map(absolute),
    })
}

/// What holds a bound task's view besides its ledger.
#[derive(Default)]
struct Seen {
    blocked: bool,
    tests: Value,
}

/// A bound task's contract, evidence ledger and current repository identity, whether an
/// attempt of it is open, and what Craft saw of the current tree's tests.
struct BoundAcceptance {
    contract: Value,
    evidence: Value,
    current: Value,
    blocked: bool,
    tests: Value,
}

/// The acceptance of the task bound to `session` (or named by `--task`), for a reader's view.
fn bound_acceptance(
    options: &Options,
    session: &str,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<BoundAcceptance, Failure> {
    let root = root(options);
    let task = bound_task(options)?.ok_or_else(|| {
        format!("session {session} has no bound task; start one with task-start or pass --task")
    })?;
    let state = crate::session::read_state(&root, session, &task, recorder, parent)?;
    let record = &state["taskRecord"];
    let contract = record
        .get("engineeringContract")
        .filter(|contract| contract.is_object())
        .cloned()
        .ok_or_else(|| {
            format!(
                "task {task} has no acceptance contract: link an issue that states acceptance criteria with ticket --issue-data, or start the task with --contract"
            )
        })?;
    let repositories = record
        .get("repositories")
        .filter(|r| craft_engine::values::truthy(*r));
    let repository = craft_platform::repository::snapshot::workspace(&root, repositories, false)?;
    let observed = crate::change_record::observed(
        &craft_platform::repository::snapshot::Reading::of(&root),
        session,
        &repository,
        repositories,
    );
    let evidence = craft_engine::session::carried_evidence(&state, &observed.sources)["taskRecord"]
        .get("acceptanceEvidence")
        .filter(|ledger| ledger.is_object())
        .cloned()
        .unwrap_or_else(|| json!({"formatVersion": 1, "records": []}));
    let current = json!({"kind": "repository",
        "identity": craft_engine::session::source(&repository)});
    Ok(BoundAcceptance {
        contract,
        evidence,
        current,
        blocked: craft_engine::session::blocked(&state),
        tests: observed.tests,
    })
}

/// Propose, decide or check one recommended action for the bound task; `--data` supplies
/// fresh host facts.
fn task_action(
    kind: crate::actions::Kind,
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    use crate::actions::Kind;
    let (Some(session), Some(task)) = (options.get("session"), bound_task(options)?) else {
        return Err("action recommendation requires --session and a task-start binding".into());
    };
    let mut input = Map::new();
    let fields: &[(&str, &str)] = match kind {
        Kind::Offer => &[
            ("action", "action"),
            ("scope", "scope"),
            ("benefit", "benefit"),
            ("evidence", "evidence"),
            ("role", "role"),
            ("profile", "profile"),
        ],
        Kind::Decision => &[
            ("id", "offer"),
            ("decision", "decision"),
            ("evidence", "evidence"),
        ],
        Kind::Check => &[("id", "offer")],
    };
    for (name, flag) in fields {
        if let Some(value) = options.get(flag) {
            input.insert(name.to_string(), json!(value));
        }
    }
    if kind == Kind::Offer
        && let Some(prior) = options.get("prior-authorization").filter(|p| !p.is_empty())
    {
        input.insert("priorAuthorization".into(), json!(prior));
    }
    let facts = match options.get("data").filter(|d| !d.is_empty()) {
        Some(file) => read_input(recorder, parent, file)?,
        None => json!({}),
    };
    let bundles = if kind == Kind::Decision {
        Vec::new()
    } else {
        required_bundles(
            options,
            if kind == Kind::Offer {
                "task-offer"
            } else {
                "task-action-check"
            },
        )?
    };
    let request = crate::actions::Request {
        root: &root(options),
        session,
        task: &task,
        kind,
        input: &Value::Object(input),
        facts: &facts,
        bundles: &bundles,
    };
    crate::actions::run(
        request,
        &mut |recorder, parent| loaded(options, recorder, parent),
        recorder,
        parent,
    )
}

/// Feature outcomes for the explicit or bound task; `task-feature` first saves one declaration.
fn task_features(
    record: bool,
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let (Some(session), Some(task)) = (options.get("session"), bound_task(options)?) else {
        return Err(
            "task outcome/worker view requires --session and a task binding or explicit --task"
                .into(),
        );
    };
    let mut input = Map::new();
    for (name, flag) in [
        ("feature", "feature"),
        ("status", "feature-status"),
        ("reason", "reason"),
        ("evidence", "evidence"),
    ] {
        if let Some(value) = options.get(flag) {
            input.insert(name.into(), json!(value));
        }
    }
    let input = Value::Object(input);
    crate::session::features(
        &root(options),
        session,
        &task,
        record.then_some(&input),
        recorder,
        parent,
    )
}

/// Worker evidence for the explicit or bound task, without dispatch.
fn worker_status(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let name = options.get("session").filter(|s| !s.is_empty()).ok_or(
        "task outcome/worker view requires --session and a task binding or explicit --task",
    )?;
    let task = match options.get("task").filter(|s| !s.is_empty()) {
        Some(t) => Some(t.to_string()),
        None => match crate::session::active_task(&root(options), Some(name)) {
            Ok(t) => t,
            Err(_) => {
                recorder.report("state", "STATE_UNAVAILABLE", Map::new(), parent);
                None
            }
        },
    }
    .ok_or("task outcome/worker view requires --session and a task binding or explicit --task")?;
    crate::workers::status(&root(options), name, &task, recorder, parent)
}

/// Session status and advice for the explicit or bound task; `--data` declares the rest.
fn session_status(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let data = match options.get("data") {
        Some(file) => read_input(recorder, parent, file)?,
        None => json!({}),
    };
    if !data.is_object() {
        return Err("session input must be a JSON object".into());
    }
    let settings = loaded(options, recorder, parent)?;
    let bundles = required_bundles(options, "session")?;
    let request = crate::status::Request {
        root: &root(options),
        input: &data,
        settings: &settings,
        session: options.get("session"),
        task: options.get("task"),
        bundles: &bundles,
    };
    crate::status::run(request, recorder, parent)
}

/// One `workspace-*` action for the explicit or bound task: `--data` supplies the artifact
/// or promotion, `--operation` the owner scope.
fn workspace(
    action: crate::scratch::Action,
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let mut data = match options.get("data").filter(|d| !d.is_empty()) {
        Some(file) => read_input(recorder, parent, file)?,
        None => json!({}),
    };
    if !data.is_object() {
        return Err("workspace input must be a JSON object".into());
    }
    if let Some(operation) = options.get("operation").filter(|o| !o.is_empty()) {
        data["operation"] = json!(operation);
    }
    let settings = loaded(options, recorder, parent)?;
    let request = crate::scratch::Request {
        root: &root(options),
        session: options.get("session"),
        task: options.get("task"),
        action,
        input: &data,
        settings: &settings,
    };
    crate::scratch::run(request, recorder, parent)
}

fn telemetry_report(options: &Options, _: &mut Recorder, _: &Operation) -> Result<Value, Failure> {
    let root = root(options);
    match (options.get("capture"), options.get("session")) {
        (Some(_), Some(_)) => Err("choose --capture or --session for telemetry-report".into()),
        (Some(capture), None) => retained::read(&root, capture),
        (None, session) => retained::report(&root, session),
    }
}

fn telemetry_capture(options: &Options, _: &mut Recorder, _: &Operation) -> Result<Value, Failure> {
    retained::capture(&root(options), options.get("session"))
}

fn telemetry_forget(options: &Options, _: &mut Recorder, _: &Operation) -> Result<Value, Failure> {
    let root = root(options);
    match (
        options.get("capture"),
        options.values.contains_key("summaries"),
    ) {
        (Some(_), true) => Err("choose --capture or --summaries for telemetry-forget".into()),
        (None, true) => retained::forget_summaries(&root),
        (capture, false) => retained::forget(&root, capture.unwrap_or_default()),
    }
}

fn state_clean(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let settings = loaded(options, recorder, parent)?;
    crate::retention::run(
        &root(options),
        &settings,
        options.values.contains_key("apply"),
    )
}

fn checkpoint_read(
    options: &Options,
    recorder: &mut Recorder,
    parent: &Operation,
) -> Result<Value, Failure> {
    let name = options.get("session").unwrap_or("manual");
    crate::checkpoint::recover(&root(options), name, recorder, parent)
}

fn settings(
    options: &Options,
    recorder: &mut Recorder,
    operation: &Operation,
) -> Result<Value, Failure> {
    let overrides = match options.get("data") {
        Some(file) => read_input(recorder, operation, file)?,
        None => json!({}),
    };
    let workers = match options.get("facts") {
        Some(file) => Some((
            read_input(recorder, operation, file)?,
            options.get("session"),
        )),
        None => None,
    };
    let preferences = options.get("preferences").map(PathBuf::from);
    let organization = options.get("organization").map(PathBuf::from);
    let request = Settings {
        preferences: preferences.as_deref(),
        organization: organization.as_deref(),
        overrides,
        workers,
    };
    let mut report = project::effective_settings(&root(options), request)?;
    // Any layer may declare the safety policy; task overrides cannot.
    report["safety"] = craft_engine::safety::layered_listing(&report);
    Ok(report)
}

/// The configuration layers and what each one set over another.
fn config(options: &Options, _: &mut Recorder, _: &Operation) -> Result<Value, Failure> {
    let preferences = options.get("preferences").map(PathBuf::from);
    let organization = options.get("organization").map(PathBuf::from);
    let apply = options.values.contains_key("apply");
    if options.values.contains_key("sync") {
        for name in ["explain", "field", "preferences"] {
            if options.values.contains_key(name) {
                return Err(format!("--sync takes no --{name}").into());
            }
        }
        return project::sync(&root(options), organization.as_deref(), apply);
    }
    if apply {
        return Err("config takes --apply only with --sync".into());
    }
    let sources = project::Sources {
        organization: organization.as_deref(),
        preferences: preferences.as_deref(),
    };
    project::layers(
        &root(options),
        sources,
        options.values.contains_key("explain"),
        options.get("field"),
    )
}

fn baseline(options: &Options, _: &mut Recorder, _: &Operation) -> Result<Value, Failure> {
    let flag = |name: &str| options.values.contains_key(name);
    crate::baseline::run(
        &root(options),
        crate::baseline::Request {
            source: options.get("source"),
            revision: options.get("revision"),
            digest: options.get("digest"),
            update: flag("update"),
            remove: flag("remove"),
            apply: flag("apply"),
        },
    )
}

/// Command help, authored in `application/text/help.json`; commands without an entry get the
/// general list. Fields the runtime owns are `null` there and filled in here.
const HELP: &str = include_str!("../text/help.json");

fn help(action: &str) -> Value {
    let mut table: Value = serde_json::from_str(HELP).unwrap_or_default();
    let mut help = match table.get_mut(action).map(Value::take) {
        Some(mut entry) => {
            match action {
                "checkpoint-save" => {
                    entry["continuationFields"] = json!(craft_engine::checkpoint::CONTINUATION);
                }
                "session-attempt" => entry["outcomes"] = json!(craft_engine::session::OUTCOMES),
                _ => {}
            }
            entry
        }
        None => json!({
            "commands": listed(),
            "detail": "Use <command> --help or docs/SESSION.md for session policy.",
        }),
    };
    help["output"] = json!(
        "Routine receipts are compact by default; --json or --verbose returns the full structured result."
    );
    help
}

/// Run one migrated command. `argv` excludes the executable name.
pub fn run(argv: &[String]) -> Outcome {
    execute(argv, false)
}

/// `run` with every command's JSON result in place of its compact receipt.
pub fn run_structured(argv: &[String]) -> Outcome {
    execute(argv, true)
}

/// The `craft <command>` process: write the streams, then post the telemetry export.
/// Without `--bundle`, guidance is accounted against the package whose launcher ran it.
pub fn main(argv: &[String]) -> i32 {
    let named = argv.first().and_then(|name| command(name));
    if named.is_some_and(|command| matches!(command.handler, Handler::Evidence)) {
        return crate::evidence::main(&argv[1..]);
    }
    let mut argv = argv.to_vec();
    let package = std::env::var(crate::PACKAGE_ROOT).unwrap_or_default();
    if named.is_some_and(|command| command.bundled)
        && !argv.iter().any(|arg| arg == "--bundle")
        && !package.is_empty()
    {
        argv.extend(["--bundle".into(), package]);
    }
    let outcome = run(&argv);
    print!("{}", outcome.stdout);
    eprint!("{}", outcome.stderr);
    crate::telemetry::Recorder::deliver(outcome.export);
    outcome.exit_code
}

/// The next step a result names, with its `craft` commands naming the package launcher.
fn launched_next(mut value: Value) -> Value {
    if let Some(next) = value["next"].as_str()
        && let std::borrow::Cow::Owned(named) = crate::launched(next)
    {
        value["next"] = json!(named);
    }
    value
}

fn execute(argv: &[String], structured: bool) -> Outcome {
    let (action, args) = argv
        .split_first()
        .map_or(("", &[][..]), |(action, args)| (action.as_str(), args));
    let command = command(action);
    if let Some(Handler::Review(review)) = command.map(|command| command.handler) {
        return crate::review::run(review, args);
    }
    let command = command.filter(|command| !matches!(command.handler, Handler::Evidence));
    let asks = args.iter().any(|arg| arg == "--help");
    if asks || matches!(action, "help" | "--help") {
        // `craft help <command>` asks about that command, as `craft <command> --help` does.
        let named = match action {
            "help" | "--help" => args.first().and_then(|name| self::command(name)),
            _ => None,
        };
        match named.map(|named| named.handler) {
            Some(Handler::Review(review)) => {
                return crate::review::run(review, &["--help".to_string()]);
            }
            Some(Handler::Evidence) => {
                return Outcome {
                    exit_code: 0,
                    stdout: crate::evidence::usage(),
                    stderr: String::new(),
                    export: None,
                };
            }
            _ => {}
        }
        let named = named.map(|named| named.name);
        let topic = named.unwrap_or(if command.is_some() { action } else { "" });
        return Outcome {
            exit_code: 0,
            stdout: render(&help(topic)),
            stderr: String::new(),
            export: None,
        };
    }
    let hint = |flag: &str| {
        let index = args.iter().position(|arg| arg == flag)?;
        args.get(index + 1)
            .filter(|value| !value.starts_with("--"))
            .map(String::as_str)
    };
    if let Err(failure) = crate::project::given_root(hint("--root")) {
        return Outcome {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("{}\n", failure.message),
            export: None,
        };
    }
    let mut recorder = Recorder::open(
        // The same project the command itself resolves, before its options are parsed.
        &crate::project::resolve_root(hint("--root")),
        hint("--session"),
        hint("--host"),
    );
    let operation = recorder.start("cli.command", None);
    let Some(command) = command else {
        // An unknown command is recorded under a fixed name, never its own text.
        recorder.complete(
            operation,
            failed("unknown", "command"),
            Some("INVALID_INPUT"),
        );
        let names = listed();
        return Outcome {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("usage: craft <{}> [options]\n", names.join("|")),
            export: recorder.finish(),
        };
    };
    let parsed = parse(action, args);
    let failed_at = if parsed.is_err() { "options" } else { "run" };
    let result = parsed
        .and_then(|options| match command.handler {
            Handler::Run(run) => run(&options, &mut recorder, &operation),
            Handler::Workspace(action) => workspace(action, &options, &mut recorder, &operation),
            Handler::Review(_) | Handler::Evidence => unreachable!("dispatched before parsing"),
        })
        .map(launched_next)
        .map_err(|mut failure| {
            failure.message = crate::launched(&failure.message).into_owned();
            failure
        });
    let outcome = match &result {
        Ok(value) => {
            recorder.complete(
                operation,
                Map::from_iter([("command".to_string(), json!(action))]),
                None,
            );
            let compact =
                !structured && !args.iter().any(|arg| arg == "--json" || arg == "--verbose");
            let text = match command.render {
                Render::Receipt(receipt) if compact => receipt(action, value),
                // A lookup reads as text; `--json` keeps the full receipt on one line.
                Render::Line if compact && value["question"]["ask"] == "implementations" => {
                    crate::implementations::text(value)
                }
                Render::Line if compact && value["question"]["ask"] == "reach" => {
                    crate::implementations::reach_text(value)
                }
                Render::Line if compact && value.get("route").is_some() => {
                    crate::question::text(value)
                }
                Render::Line if compact && value.get("matches").is_some() => {
                    crate::question::literal_text(value)
                }
                Render::Line => format!("{value}\n"),
                _ => render(value),
            };
            let failed = command.fails.is_some_and(|fails| fails(value));
            (i32::from(failed), text, String::new())
        }
        Err(failure) => {
            recorder.complete(
                operation,
                failed(action, failed_at),
                Some(failure.code("INVALID_INPUT")),
            );
            (2, String::new(), format!("{}\n", failure.message))
        }
    };
    Outcome {
        exit_code: outcome.0,
        stdout: outcome.1,
        stderr: outcome.2,
        export: recorder.finish(),
    }
}

/// The attributes of a failed command: which command, and where it stopped.
fn failed(command: &str, at: &str) -> Map<String, Value> {
    Map::from_iter([
        ("command".to_string(), json!(command)),
        ("failedAt".to_string(), json!(at)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_named_in_its_telemetry() {
        // Review commands record their own `review.command` operation.
        let recorded = COMMANDS
            .iter()
            .filter(|command| !matches!(command.handler, Handler::Review(_)));
        for command in recorded {
            assert!(
                craft_engine::telemetry::enumerated("command", command.name),
                "{} runs unnamed in telemetry",
                command.name
            );
        }
    }

    #[test]
    fn every_listed_command_answers_help_with_its_own_usage() {
        let general = help("");
        for name in listed() {
            let asked = match command(name).map(|c| c.handler) {
                Some(Handler::Evidence) => Outcome {
                    exit_code: 0,
                    stdout: crate::evidence::usage(),
                    stderr: String::new(),
                    export: None,
                },
                _ => execute(&[name.to_string(), "--help".to_string()], false),
            };
            assert_eq!(asked.exit_code, 0, "{name}");
            assert!(
                asked.stdout.contains("usage") || asked.stdout.contains(name),
                "{name}: {}",
                asked.stdout
            );
            assert_ne!(
                asked.stdout,
                render(&general),
                "{name} prints the command list"
            );
            let topic = execute(&["help".to_string(), name.to_string()], false);
            assert_eq!(topic.stdout, asked.stdout, "craft help {name}");
        }
    }

    #[test]
    fn the_help_table_parses_and_names_only_commands_whose_help_it_owns() {
        let table: Value = serde_json::from_str(HELP).expect("help.json is JSON");
        let table = table.as_object().expect("help.json is an object");
        assert!(!table.is_empty());
        for (name, entry) in table {
            let command = command(name).unwrap_or_else(|| panic!("{name} is not a command"));
            assert!(
                !matches!(command.handler, Handler::Review(_) | Handler::Evidence),
                "{name} has its own help"
            );
            assert!(entry["usage"].is_string(), "{name} has a usage line");
            for (field, value) in entry.as_object().unwrap() {
                if value.is_null() {
                    assert!(
                        help(name)[field.as_str()].is_array(),
                        "{name}.{field} is filled in"
                    );
                }
            }
        }
    }

    #[test]
    fn one_command_table_names_help_usage_and_dispatch() {
        let all: Vec<_> = COMMANDS.iter().map(|command| command.name).collect();
        let unique: std::collections::BTreeSet<_> = all.iter().collect();
        assert_eq!(unique.len(), all.len(), "command names are unique");
        let names = listed();
        assert_eq!(help("")["commands"], json!(names));
        let unknown = run(&["no-such-command".to_string()]);
        assert_eq!(unknown.exit_code, 2);
        assert_eq!(
            unknown.stderr,
            format!("usage: craft <{}> [options]\n", names.join("|"))
        );
        // A hidden command leaves both lists, yet runs and answers its own help.
        for hidden in ["checkpoint-save", "session-attempt", "worker-status"] {
            assert!(!names.contains(&hidden), "{hidden} is listed");
            assert!(help(hidden)["usage"].is_string(), "{hidden} has its help");
            let ran = run(&[hidden.to_string()]);
            assert!(!ran.stderr.starts_with("usage: craft <"), "{hidden} runs");
        }
        // Evidence streams through `main`; `run` cannot host it and treats it as unknown.
        assert_eq!(run(&["project-evidence".to_string()]).exit_code, 2);
    }
}
