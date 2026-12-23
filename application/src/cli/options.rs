//! Option scanning: every command accepts the shared option set; only selected
//! command-specific options are refused on other commands.
use crate::failure::Failure;
use serde_json::{Map, Value, json};

/// Options every command accepts, as the shared JS parser does; each command reads its own.
const OPTIONS: &[&str] = &[
    "contract",
    "acceptance-evidence",
    "view",
    "current-kind",
    "current-identity",
    "probes",
    "focus",
    "blockers",
    "expected-evidence-digest",
    "expected-task-contract",
    "repository",
    "feature",
    "feature-status",
    "reason",
    "capture",
    "review-authorization",
    "issue",
    "action",
    "scope",
    "benefit",
    "offer",
    "decision",
    "role",
    "prior-authorization",
    "facts",
    "goal",
    "stage",
    "target",
    "approach",
    "evidence",
    "outcome",
    "result",
    "next",
    "profile",
    "complete",
    "preferences",
    "root",
    "intent",
    "file",
    "host",
    "package",
    "observed-at",
    "delegate",
    "task",
    "risk",
    "operation",
    "params",
    "session",
    "data",
    "module",
    "term",
    "path",
    "max-files",
    "max-matches",
    "max-bytes",
    "available-command",
    "available-mcp-tool",
    "bundle",
    "budget-bytes",
    "verification-mode",
    "artifact",
    "json",
    "verbose",
    "max-output-bytes",
    "apply",
    "from",
    "plan",
    "reference",
    "expected-revision",
    "take-over",
    "brief",
    "ready",
    "shared",
    "escalate",
    "discard",
    "declaration",
    "callers",
    "imports",
    "section",
    "outline",
    "mentions",
    "decisions",
    "key",
    "implementations",
    "reach",
    "direction",
    "depth",
    "max-nodes",
    "max-steps",
    "after",
    "why",
    "by",
    "rejected",
    "supersedes",
    "commit-message",
    "search",
    "propose",
    "all",
    "base",
    "organization",
    "explain",
    "field",
    "install-hook",
    "ci-snippet",
    "sync",
    "ticket",
    "work",
    "criteria",
    "questions",
    "label",
    "affects",
    "accept",
    "approve",
    "proceed",
    "stop",
    "issue-data",
    "commit",
    "review",
    "response",
    "deny-secret-files",
    "fail-closed",
    "offline",
    "text",
    "drop",
    "list",
    "since",
    "prompt",
    "source",
    "revision",
    "digest",
    "update",
    "remove",
    "spec",
    "change",
    "out",
    "summaries",
    "powershell",
];
const FLAGS: &[&str] = &[
    "apply",
    "deny-secret-files",
    "fail-closed",
    "offline",
    "delegate",
    "json",
    "verbose",
    "complete",
    "blockers",
    "take-over",
    "brief",
    "ready",
    "shared",
    "escalate",
    "discard",
    "propose",
    "all",
    "explain",
    "install-hook",
    "sync",
    "approve",
    "proceed",
    "stop",
    "list",
    "update",
    "remove",
    "summaries",
    "powershell",
];
const REPEATED: &[&str] = &[
    "repository",
    "file",
    "risk",
    "term",
    "path",
    "available-command",
    "available-mcp-tool",
    "bundle",
    "reference",
    "rejected",
    "label",
    "affects",
    "spec",
    "change",
];

#[derive(Default)]
pub(super) struct Options {
    pub(super) values: Map<String, Value>,
}

impl Options {
    pub(super) fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).and_then(Value::as_str)
    }
}

pub(super) fn parse(action: &str, args: &[String]) -> Result<Options, Failure> {
    let mut options = Options::default();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let name = arg
            .strip_prefix("--")
            .filter(|name| OPTIONS.contains(name))
            .ok_or_else(|| format!("unknown argument: {arg}"))?;
        index += 1;
        if FLAGS.contains(&name) {
            if options.values.insert(name.into(), json!(true)).is_some() {
                return Err(format!("duplicate option --{name}").into());
            }
            continue;
        }
        let value = args
            .get(index)
            .filter(|value| !value.starts_with("--"))
            .ok_or_else(|| format!("missing value for {arg}"))?;
        index += 1;
        if REPEATED.contains(&name) {
            options
                .values
                .entry(name)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .expect("repeated option")
                .push(json!(value));
        } else if options.values.insert(name.into(), json!(value)).is_some() {
            return Err(format!("duplicate option {arg}").into());
        }
    }
    let present = |name: &str| options.values.contains_key(name);
    let asked = craft_engine::discovery::question::ASKS
        .iter()
        .filter(|(name, _)| present(name))
        .count();
    if (asked > 0 || present("after")) && action != "locate" {
        return Err("structural questions and --after are supported by locate".into());
    }
    let asked = asked + usize::from(present("implementations")) + usize::from(present("reach"));
    if present("implementations") && action != "locate" {
        return Err("--implementations is supported by locate".into());
    }
    if let Some(name) = ["direction", "depth", "max-nodes", "max-steps"]
        .iter()
        .find(|name| present(name))
        .filter(|_| !present("reach"))
    {
        return Err(format!("--{name} is supported by locate --reach").into());
    }
    if asked > 1 || asked == 1 && (present("term") || present("data")) {
        return Err("locate takes one structural question or literal --term values".into());
    }
    if let Some(name) = ["why", "by", "rejected", "supersedes"]
        .iter()
        .find(|name| present(name))
        .filter(|_| action != "task-decide")
    {
        return Err(format!("--{name} is supported by task-decide").into());
    }
    if ["text", "drop", "list"].iter().any(|name| present(name)) && action != "keep-rule" {
        return Err("--text, --drop and --list are supported by keep-rule".into());
    }
    if present("summaries") && action != "telemetry-forget" {
        return Err("--summaries is supported by telemetry-forget".into());
    }
    if present("since") && action != "report" {
        return Err("--since is supported by report".into());
    }
    if present("commit-message") && action != "standards" {
        return Err("--commit-message is supported by standards".into());
    }
    if present("response") && action != "operation" {
        return Err("--response is supported by operation".into());
    }
    if present("propose") && action != "standards" {
        return Err("--propose is supported by standards".into());
    }
    if let Some(name) = ["all", "base", "install-hook", "ci-snippet"]
        .iter()
        .find(|name| present(name))
        && action != "check"
    {
        return Err(format!("--{name} is supported by check").into());
    }
    if let Some(name) = [
        "ticket",
        "work",
        "criteria",
        "questions",
        "label",
        "affects",
        "accept",
        "issue-data",
        "commit",
        "review",
        "proceed",
        "stop",
    ]
    .iter()
    .find(|name| present(name))
        && action != "ticket"
    {
        return Err(format!("--{name} is supported by ticket").into());
    }
    if present("explain") && !["config", "route"].contains(&action) {
        return Err("--explain is supported by config and route".into());
    }
    if let Some(name) = ["field", "sync"].iter().find(|name| present(name))
        && action != "config"
    {
        return Err(format!("--{name} is supported by config").into());
    }
    if let Some(name) = ["source", "revision", "digest", "update", "remove"]
        .iter()
        .find(|name| present(name))
        && action != "baseline"
    {
        return Err(format!("--{name} is supported by baseline").into());
    }
    if present("prompt") && action != "route" {
        return Err("--prompt is supported by route".into());
    }
    if present("organization") && !["config", "settings"].contains(&action) {
        return Err("--organization is supported by config and settings".into());
    }
    if present("deny-secret-files") && action != "doctor" {
        return Err("--deny-secret-files is supported by doctor".into());
    }
    if present("fail-closed") && action != "doctor" {
        return Err("--fail-closed is supported by doctor".into());
    }
    if present("offline") && action != "doctor" {
        return Err("--offline is supported by doctor".into());
    }
    if present("search") && action != "anchors" {
        return Err("--search is supported by anchors".into());
    }
    if present("contract")
        && !["task-start", "acceptance-view", "acceptance-import"].contains(&action)
    {
        return Err(
            "--contract is supported by task-start, acceptance-view and acceptance-import".into(),
        );
    }
    if let Some(name) = ["spec", "change", "out"].iter().find(|name| present(name))
        && action != "acceptance-import"
    {
        return Err(format!("--{name} is supported by acceptance-import").into());
    }
    if present("acceptance-evidence") && !["task-step", "acceptance-view"].contains(&action) {
        return Err("--acceptance-evidence is supported by task-step and acceptance-view".into());
    }
    if ["expected-task-contract", "expected-evidence-digest"]
        .iter()
        .any(|name| present(name))
        && action != "task-step"
    {
        return Err("structured evidence options require task-step".into());
    }
    let view_option = [
        "view",
        "current-kind",
        "current-identity",
        "probes",
        "focus",
        "blockers",
    ]
    .iter()
    .find(|name| present(name));
    if let Some(name) = view_option.filter(|_| action != "acceptance-view") {
        return Err(format!("--{name} is supported by acceptance-view").into());
    }
    if present("take-over") && !["task-start", "plan-update", "plan-release"].contains(&action) {
        return Err("--take-over is supported by task-start, plan-update and plan-release".into());
    }
    if present("issue") && !["task-start", "review-prepare"].contains(&action) {
        return Err("--issue is supported by task-start and review-prepare".into());
    }
    if present("ready") && action != "task-start" {
        return Err("--ready is supported by task-start".into());
    }
    if present("shared") && action != "plan-assign" {
        return Err("--shared is supported by plan-assign".into());
    }
    if ["escalate", "discard"].iter().any(|name| present(name)) && action != "plan-integrate" {
        return Err("--escalate and --discard are supported by plan-integrate".into());
    }
    if present("brief") && action != "plan-envelope" {
        return Err("--brief is supported by plan-envelope".into());
    }
    if present("repository") && !["task-start", "checkpoint-save"].contains(&action) {
        return Err("--repository is supported by task-start and checkpoint-save; other commands reuse the saved scope".into());
    }
    Ok(options)
}
