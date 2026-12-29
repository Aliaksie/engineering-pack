//! `craft hook <host> <lifecycle> --package <name> --handler <handler> [--scope shell]`:
//! one host hook event from the host's own payload on stdin to its wire output. The host
//! mapping table is the data the build uses to register hooks.
use crate::telemetry::Recorder;
use craft_engine::delivery::budget::{self, Ceiling, Piece, Unit};
use craft_engine::session::test_runs;
use craft_engine::values::js_length;
use craft_platform::files;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::Path;

pub(crate) mod delivered;
pub(crate) mod delivery;
pub mod host;
pub(crate) mod next_call;
mod safety;
pub(crate) mod stop_review;
pub(crate) mod text;

const MAX_INPUT: usize = 1024 * 1024;
/// How much of an unread input is searched for the tool it names.
const TOOL_PEEK_BYTES: usize = 8 * 1024;
/// The ceiling for a host whose table states none.
const CONTEXT_BYTES: usize = 9_000;
/// Room for the JSON around the context where the ceiling holds the whole answer.
const ENVELOPE_BYTES: usize = 128;
/// How much of a long test output's end is read for the runner's summary.
const RUN_TAIL_BYTES: usize = 65_536;
const HOSTS: &str = include_str!("../../hosts/hooks.json");
const PLANNING: &str = include_str!("../../hosts/planning.json");
/// How many answered questions of one question tool call are read, and how long each text.
const ANSWERS: usize = 8;
const ANSWER_CHARS: usize = 2048;

pub struct Wire {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

struct Hook {
    host: String,
    lifecycle: String,
    package: String,
    handler: String,
    shell: bool,
}

fn arguments(args: &[String]) -> Result<Hook, String> {
    let [host, lifecycle, rest @ ..] = args else {
        return Err("usage: craft hook <host> <lifecycle> --package <name> --handler <handler> [--scope shell]".into());
    };
    let (mut package, mut handler, mut shell) = (None, None, false);
    let mut options = rest.iter();
    while let Some(option) = options.next() {
        let value = options
            .next()
            .ok_or_else(|| format!("{option} requires a value"))?;
        match option.as_str() {
            "--package" => package = Some(value.clone()),
            "--handler" => handler = Some(value.clone()),
            "--scope" if value == "shell" || value == "any" => shell = value == "shell",
            _ => return Err(format!("unknown hook option {option} {value}")),
        }
    }
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host hook table");
    if table.get(host).is_none() {
        return Err(format!("unknown hook platform {host}"));
    }
    Ok(Hook {
        host: host.clone(),
        lifecycle: lifecycle.clone(),
        package: package.ok_or("--package is required")?,
        handler: handler.ok_or("--handler is required")?,
        shell,
    })
}

/// Whether the host lists plugin skills as `<package>:<skill>`; otherwise skills live in one
/// flat folder as `<package>-<skill>`.
fn plugin_names(host: &str) -> bool {
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host hook table");
    table[host]["listing"]["names"] == "plugin"
}

/// The host's registration of this event, if it supports one.
fn mapping(host: &str, lifecycle: &str) -> Option<Value> {
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host hook table");
    table[host]["events"].get(lifecycle).cloned()
}

/// Whether a shell command runs after `lifecycle` unless its hook refuses it: a tool call, or a
/// command a skill runs while it loads.
pub(crate) fn precedes_command(lifecycle: &str) -> bool {
    matches!(lifecycle, "before-tool" | "before-skill-command")
}

/// The question shown to the user where `host` hands a tool call to them at `lifecycle` and
/// the decision asks first; `None` where it refuses the call instead.
pub(crate) fn asked<'a>(result: &'a Value, host: &str, lifecycle: &str) -> Option<&'a str> {
    mapping(host, lifecycle)
        .filter(|mapping| mapping["ask"] == true)
        .and(result["ask"].as_str())
}

/// What `host` puts before a shell command its user types in the session, where that command
/// is known to reach no tool hook; `None` where it has no such command or that is unknown.
pub(crate) fn user_shell(host: &str) -> Option<String> {
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host hook table");
    table[host]["userShell"]["prefix"]
        .as_str()
        .map(str::to_owned)
}

/// The directory `host` was opened in, where it names one to its hooks in the environment:
/// the shell's directory in the payload moves with the session, this one does not.
fn project_directory(host: &str) -> Option<String> {
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host hook table");
    let variable = table[host]["projectDirectory"].as_str()?;
    std::env::var(variable)
        .ok()
        .filter(|directory| std::path::Path::new(directory).is_absolute())
}

/// The scratch directory `host` gives a session for temporary files, where it names one to
/// its hooks in the environment: a background Claude Code session's `$CLAUDE_JOB_DIR/tmp`.
pub(crate) fn scratch_directory(host: &str) -> Option<String> {
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host hook table");
    let entry = &table[host]["scratchDirectory"];
    let base = std::env::var(entry["variable"].as_str()?).ok()?;
    let base = std::path::Path::new(&base);
    if !base.is_absolute() {
        return None;
    }
    let directory = match entry["path"].as_str() {
        Some(path) => base.join(path),
        None => base.to_path_buf(),
    };
    Some(directory.to_string_lossy().into_owned())
}

/// The host's own tool for a planning `responsibility` (`question`, `approval`, `tasks`) when
/// the planning table makes the host's path the active one; otherwise Craft's own path is.
pub(crate) fn host_path(host: &str, responsibility: &str) -> Option<String> {
    let table: Value = serde_json::from_str(PLANNING).expect("embedded host planning table");
    let entry = &table[host][responsibility];
    (entry["path"] == "host")
        .then(|| entry["tool"].as_str().map(str::to_owned))
        .flatten()
}

/// The tool `host` gives the model to ask the user a question with choices, where it has one.
pub(crate) fn question_tool(host: &str) -> Option<String> {
    host_path(host, "question")
}

/// Who reviews a planned delivery on `host`: a separate agent started with the host's own
/// tool where the planning table names one.
pub(crate) fn reviewer(host: Option<&str>) -> craft_engine::ticket::Reviewer {
    craft_engine::ticket::reviewer(host.and_then(|host| host_path(host, "reviewer")).as_deref())
}

/// The questions a host's approval tool asked and the answers the user chose, as
/// `[{question, answer}]`, from the payload after it ran: Claude's `AskUserQuestion` reports
/// `answers` as an object from each question to the chosen label. Bounded in count and length.
fn answers(payload: &Value) -> Option<Value> {
    let response = first(payload, &["tool_response", "tool_output", "toolResult"])?;
    let pairs: Vec<Value> = response["answers"]
        .as_object()?
        .iter()
        .filter_map(|(question, answer)| Some((question, answer.as_str()?)))
        .filter(|(question, answer)| {
            js_length(question) <= ANSWER_CHARS && js_length(answer) <= ANSWER_CHARS
        })
        .take(ANSWERS)
        .map(|(question, answer)| {
            json!({"question": question, "answer": answer, "options": options(payload, question)})
        })
        .collect();
    (!pairs.is_empty()).then(|| json!(pairs))
}

/// The option labels the tool call offered for `question`.
fn options(payload: &Value, question: &str) -> Vec<String> {
    payload["tool_input"]["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|asked| asked["question"] == question)
        .flat_map(|asked| asked["options"].as_array().into_iter().flatten())
        .filter_map(|option| option["label"].as_str())
        .filter(|label| js_length(label) <= ANSWER_CHARS)
        .take(ANSWERS)
        .map(str::to_owned)
        .collect()
}

/// The most context one hook answer gives `host`: under the cap past which the host replaces or
/// cuts the answer. A host known to count the text it reads out of the answer is held to that
/// text; for any other the whole JSON answer stays under the ceiling, with the `notice` in it.
fn ceiling(host: &str, notice: Option<&str>) -> Ceiling {
    let table: Value = serde_json::from_str(HOSTS).expect("embedded host hook table");
    let bytes = table[host]["contextBytes"]
        .as_u64()
        .map_or(CONTEXT_BYTES, |bytes| bytes as usize);
    if table[host]["contextUnit"]["counts"] == "text" {
        return Ceiling {
            bytes,
            unit: Unit::Text,
        };
    }
    let unit = Unit::Encoded;
    let around = ENVELOPE_BYTES + notice.map_or(0, |notice| unit.measure(notice));
    Ceiling {
        bytes: bytes.saturating_sub(around),
        unit,
    }
}

/// Whether `host` shows the user a message a hook returns at `lifecycle`.
pub(crate) fn shows_notice(host: &str, lifecycle: &str) -> bool {
    mapping(host, lifecycle).is_some_and(|m| m["notice"] == true)
}

/// Whether context found at an event reaches the model: in the host's answer to it, or at the
/// host's next model call where the event itself takes none.
fn carries_context(mapping: &Value) -> bool {
    mapping["context"] == true || mapping["nextCall"] == true
}

/// Whether context found at `lifecycle` on `host` is held for the host's next model call:
/// Antigravity's tool hooks take no context, its hook before every model call does.
pub(crate) fn holds_for_next_call(host: &str, lifecycle: &str) -> bool {
    mapping(host, lifecycle).is_some_and(|m| m["nextCall"] == true)
}

/// Whether `lifecycle` is the one tool hook that delivers an edit's context on `host`: before
/// the tool runs where the host shows context there, otherwise after it.
pub(crate) fn delivers_edit_context(host: &str, lifecycle: &str) -> bool {
    let shows = |lifecycle| mapping(host, lifecycle).is_some_and(|m| carries_context(&m));
    match lifecycle {
        "before-tool" => shows("before-tool"),
        "after-tool" => !shows("before-tool") && shows("after-tool"),
        _ => false,
    }
}

/// JSON text with lone UTF-16 surrogate escapes replaced by U+FFFD. JavaScript accepts
/// them; rejecting the whole payload would hide the rest of the command from policy.
pub(crate) fn repair_surrogates(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("\\u") {
        return text.into();
    }
    let bytes = text.as_bytes();
    let unit = |at: usize| -> Option<u16> {
        (bytes.get(at) == Some(&b'\\') && bytes.get(at + 1) == Some(&b'u'))
            .then(|| text.get(at + 2..at + 6))
            .flatten()
            .and_then(|hex| u16::from_str_radix(hex, 16).ok())
    };
    let (mut output, mut copied, mut index, mut in_string) = (String::new(), 0, 0, false);
    while index < bytes.len() {
        match bytes[index] {
            b'"' => in_string = !in_string,
            b'\\' if in_string => {
                if let Some(first) = unit(index) {
                    let high = (0xD800..0xDC00).contains(&first);
                    let paired =
                        high && unit(index + 6).is_some_and(|u| (0xDC00..0xE000).contains(&u));
                    if paired {
                        index += 12;
                        continue;
                    }
                    if (0xD800..0xE000).contains(&first) {
                        output.push_str(&text[copied..index]);
                        output.push_str("\\ufffd");
                        index += 6;
                        copied = index;
                        continue;
                    }
                }
                index += 2;
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    if copied == 0 {
        return text.into();
    }
    output.push_str(&text[copied..]);
    output.into()
}

/// The tool and working directory an unread input states near its start (`"tool_name":
/// "Bash"`, `"cwd"`). Hosts send them before the tool's input and result, so a payload too
/// large to read still says where it runs and whether a shell command is about to. Each value
/// is decoded as the JSON string it is (a Windows directory arrives with escaped backslashes);
/// one that does not end within the bytes looked at is left out.
fn peeked(bytes: &[u8]) -> Value {
    // Never the session: partial input does not claim one.
    const FIELDS: [&str; 3] = ["tool_name", "toolName", "cwd"];
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(TOOL_PEEK_BYTES)]);
    let mut found = serde_json::Map::new();
    for field in FIELDS {
        let key = format!("\"{field}\"");
        let value = text.find(&key).and_then(|at| {
            let rest = text[at + key.len()..].trim_start().strip_prefix(':')?;
            let literal = rest.trim_start();
            let body = literal.strip_prefix('"')?;
            // The closing quote is the first one no backslash escapes.
            let (mut end, mut escaped) = (None, false);
            for (index, character) in body.char_indices() {
                match character {
                    _ if escaped => escaped = false,
                    '\\' => escaped = true,
                    '"' => {
                        end = Some(index);
                        break;
                    }
                    _ => {}
                }
            }
            serde_json::from_str::<String>(&literal[..end? + 2]).ok()
        });
        if let Some(value) = value {
            found.insert(field.to_owned(), json!(value));
        }
    }
    Value::Object(found)
}

/// `{payload, inputStatus, inputError}` as the host delivered it, bounded to 1 MiB. An
/// oversized payload keeps only the plain fields it starts with.
fn read_payload(input: &mut dyn Read) -> (Value, &'static str, Option<String>) {
    let mut bytes = Vec::new();
    match input.take(MAX_INPUT as u64 + 1).read_to_end(&mut bytes) {
        Err(error) => (json!({}), "read-failure", Some(error.to_string())),
        Ok(_) if bytes.len() > MAX_INPUT => (
            peeked(&bytes),
            "oversized",
            Some("hook input exceeds 1 MiB".into()),
        ),
        Ok(_) => {
            let text = String::from_utf8_lossy(&bytes);
            match serde_json::from_str::<Value>(&repair_surrogates(&text)) {
                Ok(payload @ Value::Object(_)) => (payload, "complete", None),
                _ => (json!({}), "invalid", None),
            }
        }
    }
}

/// JavaScript `String(value)` for the shapes a tool name can take.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    js_string(item)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

fn first<'a>(payload: &'a Value, names: &[&str]) -> Option<&'a Value> {
    names
        .iter()
        .map(|name| &payload[*name])
        .find(|value| !value.is_null())
}

fn tool(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let any =
        |names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(&lower)) && name.is_ascii();
    if any(&[
        "bash",
        "shell",
        "powershell",
        "pwsh",
        "exec_command",
        "run_shell_command",
        "run_command",
    ]) {
        "shell"
    } else if any(&[
        "edit",
        "write",
        "multiedit",
        "apply_patch",
        "replace",
        "write_file",
        "edit_file",
        "write_to_file",
        "replace_file_content",
        "multi_replace_file_content",
        "patch",
    ]) {
        "edit"
    } else if any(&["read", "read_file", "view", "view_file"]) {
        "read"
    } else {
        "other"
    }
}

/// How many files of one tool call the safety policy judges.
const NAMED_FILES: usize = 64;

/// How many files of one patch an edit event names: as many as a session's intent record
/// keeps, so every file a patch names is routed and stays in the session's scope.
const PATCH_FILES: usize = craft_engine::delivery::INTENT_FILES;

/// The files a patch in the `apply_patch` format writes, in order and once each: added,
/// updated and deleted files and the target of a move. Text without `*** Begin Patch`
/// names none.
fn patch_files(patch: &str) -> Vec<String> {
    if !patch.trim_start().starts_with("*** Begin Patch") {
        return Vec::new();
    }
    let mut files: Vec<String> = Vec::new();
    for line in patch.lines() {
        let path = [
            "*** Add File: ",
            "*** Update File: ",
            "*** Delete File: ",
            "*** Move to: ",
        ]
        .iter()
        .find_map(|header| line.strip_prefix(header))
        .map(str::trim)
        .filter(|path| !path.is_empty());
        if let Some(path) = path
            && !files.iter().any(|f| f == path)
        {
            files.push(path.to_string());
            if files.len() == PATCH_FILES {
                break;
            }
        }
    }
    files
}

/// The payload under the field names the hook reads: OpenCode's plugin event is translated,
/// every other host's payload is read as sent.
fn host_payload(host: &str, payload: Value) -> Value {
    if host == "opencode" {
        opencode_payload(&payload)
    } else {
        payload
    }
}

/// OpenCode hands a plugin its own event: `{sessionID, tool, input, result}` at a tool call,
/// `{prompt: {text}}` at a prompt. Craft's plugin passes it on with the session's directory
/// and, at a turn end, `continued` when the turn is one Craft continued. The same facts under
/// the field names other hosts send. A shell result is `{output: {output, exitCode}}`, other
/// tools give their output text.
fn opencode_payload(event: &Value) -> Value {
    let mut payload = json!({
        "cwd": event["cwd"], "session_id": event["sessionID"],
        "tool_name": event["tool"], "tool_input": event["input"],
        "prompt": event["prompt"]["text"],
    });
    let result = &event["result"];
    if result.is_object() {
        let output = &result["output"];
        let text = output["output"].as_str().or(output.as_str()).map_or_else(
            || {
                result["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            },
            str::to_owned,
        );
        let exit = output["exitCode"]
            .as_i64()
            .or(result["metadata"]["exit"].as_i64());
        payload["tool_response"] = json!({"output": text, "exit_code": exit});
    }
    if event["continued"] == true {
        payload["stop_hook_active"] = json!(true);
    }
    if let Some(fields) = payload.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    payload
}

/// The normalized event alone, as the frozen host contracts record it.
#[cfg(test)]
fn normalize(payload: &Value, host: &str, lifecycle: &str) -> Value {
    normalized(payload, host, lifecycle).0
}

/// Most places one search tool call names that Craft reads; past it they are unknown.
const SEARCH_PLACES: usize = 64;

/// The host-neutral event in a host payload: `{event, host, tool, contextSupported, cwd,
/// command, file?, prompt, session?}`. Beside it, what a tool call names that no built-in
/// name marks secret (`{files, filters}`, or null): judged against the patterns a
/// configuration layer declares once settings are loaded.
fn normalized(payload: &Value, host: &str, lifecycle: &str) -> (Value, Value) {
    let mut unjudged = Value::Null;
    // Antigravity nests the call as `toolCall: {name, args}` with capitalized argument names.
    let call = &payload["toolCall"];
    let name = first(payload, &["tool_name", "toolName"])
        .or_else(|| call.get("name"))
        .map_or_else(String::new, js_string);
    let mut input = first(payload, &["tool_input", "toolArgs"])
        .or_else(|| call.get("args"))
        .cloned()
        .unwrap_or(json!({}));
    // Copilot passes JSON arguments as text, and an edit's patch (`apply_patch`) as bare text.
    if let Value::String(text) = &input {
        input = serde_json::from_str(&repair_surrogates(text)).unwrap_or_else(|_| {
            if tool(&name) == "edit" && !patch_files(text).is_empty() {
                json!({"command": text})
            } else {
                json!({})
            }
        });
    }
    let text = |value: &Value| value.as_str().map(str::to_string);
    let cwd = text(&payload["cwd"]).unwrap_or_else(|| {
        std::env::current_dir()
            .map(|dir| dir.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let mut event = json!({
        "event": lifecycle, "host": host, "tool": tool(&name),
        "contextSupported": mapping(host, lifecycle).is_some_and(|m| carries_context(&m)),
        "cwd": cwd,
        "command": text(&input["command"]).or_else(|| text(&input["cmd"]))
            .or_else(|| text(&input["CommandLine"])).unwrap_or_default(),
    });
    if event["tool"] == "shell" {
        // A PowerShell tool's command is PowerShell's: its quoting and escapes are not Bash's.
        if name.eq_ignore_ascii_case("powershell") || name.eq_ignore_ascii_case("pwsh") {
            event["powershell"] = json!(true);
        }
        // The folder the host runs the command in, when the call names one (OpenCode
        // `workdir`): where a search in it reads starts there. A value Craft cannot read leaves
        // it unknown (`false`).
        if let Some(folder) = ["workdir", "Cwd"]
            .iter()
            .map(|key| &input[*key])
            .find(|value| !value.is_null() && value != &&json!(""))
        {
            event["commandDirectory"] = match folder.as_str() {
                Some(folder) if js_length(folder) <= 4096 => json!(folder),
                _ => json!(false),
            };
        }
    }
    // Antigravity types into a command it started through `manage_task`: that input reaches a
    // shell as surely as the command did, so shell policy judges it as one.
    if name.eq_ignore_ascii_case("manage_task") && input["Action"] == "send_input" {
        event["tool"] = json!("shell");
        event["command"] = json!(text(&input["Input"]).unwrap_or_default());
    }
    if let Some(file) = text(&input["file_path"])
        .or_else(|| text(&input["path"]))
        .or_else(|| text(&input["Path"]))
    {
        event["file"] = json!(file);
    } else if event["tool"] == "edit"
        && let Some(files) = input["command"]
            .as_str()
            .map(patch_files)
            .filter(|files| !files.is_empty())
    {
        // Codex `apply_patch` passes the patch, not a path: the files are in its headers.
        event["file"] = json!(files[0]);
        event["files"] = json!(files);
    }
    // The first file or search filter a tool call names that reaches secret files, judged
    // by the built-in names alone: `Read`/`view`/`read_file`, a search's `path` and `glob` or
    // `include`, Gemini `read_many_files`, notebooks and the files of a patch.
    if lifecycle == "before-tool" && event["tool"] != "shell" {
        let patch = event["files"].as_array().into_iter().flatten();
        let named: Vec<&str> = [
            "file_path",
            "path",
            "absolute_path",
            "notebook_path",
            "Path",
        ]
        .iter()
        .map(|key| &input[*key])
        .chain(input["paths"].as_array().into_iter().flatten())
        .chain(patch)
        .filter_map(Value::as_str)
        .take(NAMED_FILES)
        .collect();
        let filters: Vec<&str> = ["glob", "include"]
            .iter()
            .filter_map(|key| input[*key].as_str())
            .collect();
        if let Some(secret) = craft_engine::safety::named_secret(&named, &filters) {
            event["secret"] = json!(secret);
        } else if !named.is_empty() || !filters.is_empty() {
            unjudged = json!({"files": named, "filters": filters});
        }
    }
    // The host's id of the tool call (Claude and Codex `tool_use_id`, Copilot `toolCallId`),
    // so an event the host sends twice is counted once.
    if let Some(call) = first(
        payload,
        &[
            "tool_use_id",
            "toolCallId",
            "tool_call_id",
            "call_id",
            "callID",
        ],
    )
    .and_then(Value::as_str)
    .filter(|id| !id.is_empty() && js_length(id) <= 256)
    {
        event["call"] = json!(call);
    }
    // A content search tool's pattern (Claude `Grep`, Copilot `rg`, Gemini
    // `search_file_content`, Antigravity `grep_search`, OpenCode `grep`). Another tool's
    // `pattern`, such as `Glob` or an MCP tool's argument, is no search of the project's files.
    // Antigravity CLI 1.5.16 has no search tool: its searches are `run_command` shell lines.
    let searcher = name.to_ascii_lowercase();
    let searcher = searcher.contains("grep") || searcher.contains("search") || searcher == "rg";
    if let Some(pattern) = text(&input["pattern"]).filter(|p| searcher && js_length(p) <= 256) {
        event["pattern"] = json!(pattern);
        // Where it searches, so a search of another checkout is not answered from this one's
        // index: Claude and OpenCode `path` and Copilot `paths` as recorded, Gemini `dir_path`
        // and Antigravity `SearchPath` as their tool schemas name them (no recorded session
        // has such a tool). A folder Craft cannot read leaves the places unknown: an empty list.
        let named = ["path", "paths", "dir_path", "SearchPath"]
            .iter()
            .map(|key| &input[*key])
            .find(|value| !value.is_null() && value != &&json!(""));
        if let Some(named) = named {
            let places: Option<Vec<&str>> = match named {
                Value::String(path) => Some(vec![path.as_str()]),
                Value::Array(paths) => paths.iter().map(Value::as_str).collect(),
                _ => None,
            };
            let places = places
                .filter(|places| {
                    !places.is_empty()
                        && places.len() <= SEARCH_PLACES
                        && places
                            .iter()
                            .all(|path| !path.is_empty() && js_length(path) <= 4096)
                })
                .unwrap_or_default();
            event["searchPaths"] = json!(places);
        }
    }
    // Antigravity repeats the user's last message on every event; only a prompt event reads it.
    let prompt = text(&payload["prompt"]).or_else(|| {
        (lifecycle == "before-prompt")
            .then(|| text(&payload["lastUserInput"]))
            .flatten()
    });
    event["prompt"] = json!(prompt.unwrap_or_default());
    // A session the user started by clearing another one: Claude, Codex and Gemini say so.
    if lifecycle == "session-start" && payload["source"] == "clear" {
        event["cleared"] = json!(true);
    }
    if lifecycle == "session-start" && payload["source"] == "resume" {
        event["resumed"] = json!(true);
    }
    // The host is already continuing a stop a hook held: Claude, Codex, Gemini and
    // Antigravity say so, Cursor counts the follow-ups it submitted.
    if payload["stop_hook_active"] == true
        || payload["continuationActive"] == true
        || payload["loop_count"].as_u64().is_some_and(|n| n > 0)
    {
        event["stopActive"] = json!(true);
    }
    if let Some(session) = first(
        payload,
        &[
            "session_id",
            "sessionId",
            "conversation_id",
            "conversationId",
        ],
    )
    .and_then(Value::as_str)
    .filter(|s| js_length(s) <= 512)
    {
        event["session"] = json!(session);
    }
    (event, unjudged)
}

/// The runner's verdict on a test command the host just ran, from the tool result it reports.
/// Hosts differ: Claude reports success and failure as separate events (the failure's
/// `error` starts with `Exit code N`) and keeps a long output in a file whose end holds the
/// summary; Codex passes the output text without an exit code. A host event declared as a
/// failure never passes; one without an exit code or a summary (a rejected or timed-out call)
/// stays `unknown`. An interrupted call, or one the host moved to the background, has not
/// finished and says nothing about the run; a background one the host names is returned as
/// `{background: {task, output}}`, to be observed when its result arrives.
fn test_run(payload: &Value, host: &str, lifecycle: &str, command: &str) -> Option<Value> {
    if !matches!(lifecycle, "after-tool" | "after-tool-failure")
        || !test_runs::is_test_command(command)
    {
        return None;
    }
    let response = first(
        payload,
        &["tool_response", "tool_output", "toolResult", "tool_result"],
    );
    let unfinished = payload["is_interrupt"] == true
        || payload["tool_input"]["run_in_background"] == true
        || response.is_some_and(|r| {
            r["interrupted"] == true || r.get("backgroundTaskId").is_some_and(|id| !id.is_null())
        });
    if unfinished {
        let response = response?;
        let task = response["backgroundTaskId"].as_str()?;
        return Some(
            json!({"background": {"task": task, "output": response["backgroundOutputPath"]}}),
        );
    }
    let outcome = mapping(host, lifecycle).and_then(|m| m["outcome"].as_str().map(str::to_owned));
    let mut exit = (outcome.as_deref() == Some("success")).then_some(0);
    let mut output = String::new();
    match response {
        Some(Value::String(text)) => output.clone_from(text),
        Some(Value::Object(response)) => {
            if let Some(path) = response.get("persistedOutputPath").and_then(Value::as_str)
                && let Ok(tail) = files::read_tail(Path::new(path), RUN_TAIL_BYTES)
            {
                output = String::from_utf8_lossy(&tail).into_owned();
            }
            if output.is_empty() {
                for key in [
                    "stdout",
                    "output",
                    "textResultForLlm",
                    "llmContent",
                    "stderr",
                ] {
                    if let Some(text) = response.get(key).and_then(Value::as_str) {
                        output.push_str(text);
                        output.push('\n');
                    }
                }
            }
            if let Some(code) = ["exit_code", "exitCode"]
                .iter()
                .find_map(|key| response.get(*key).and_then(Value::as_i64))
            {
                exit = Some(code);
            }
        }
        _ => {}
    }
    if let Some(error) = payload["error"].as_str() {
        let (head, rest) = error.split_once('\n').unwrap_or((error, ""));
        // Claude reports `Exit code N` with the output after it; Antigravity `exit status N`.
        match head
            .strip_prefix("Exit code ")
            .or_else(|| head.strip_prefix("exit status "))
            .and_then(|code| code.trim().parse().ok())
        {
            Some(code) => {
                exit = Some(code);
                output = rest.to_owned();
            }
            None => output = error.to_owned(),
        }
    }
    // A result with no output and no failing exit code (a command still running, or a host
    // that reports success without output) says nothing about the run.
    if output.trim().is_empty() && exit.is_none_or(|code| code == 0) {
        return None;
    }
    let mut verdict = test_runs::classify_command(exit, &output, command);
    if outcome.as_deref() == Some("failure") && verdict["result"] != "failed" {
        // A failed call never passes; without a summary or exit code it may not have run.
        if verdict["result"] == "passed" {
            verdict["result"] = json!("failed");
        }
        verdict["reason"] = json!("tool-failed");
    }
    Some(verdict)
}

/// Facts for the native `host` handler; shell-scoped hooks, delivery and any hook before a
/// shell command (which the safety policy judges) receive the command with its folder and call
/// id, and only delivery the file, prompt and search pattern.
fn facts(hook: &Hook, event: &Value, named: &Value, status: &str) -> Value {
    let mut facts = json!({
        "handler": hook.handler, "host": hook.host, "package": hook.package, "lifecycle": hook.lifecycle,
        "scope": if hook.shell { "shell" } else { "any" }, "inputStatus": status, "tool": event["tool"],
        "contextSupported": event["contextSupported"], "cwd": event["cwd"], "session": event["session"],
    });
    if let Some(directory) = project_directory(&hook.host) {
        facts["projectDirectory"] = json!(directory);
    }
    if hook.shell || precedes_command(&hook.lifecycle) && event["tool"] == "shell" {
        facts["command"] = event["command"].clone();
        for key in ["commandDirectory", "call"] {
            if let Some(value) = event.get(key) {
                facts[key] = value.clone();
            }
        }
    }
    if let Some(secret) = event.get("secret") {
        facts["secret"] = secret.clone();
    }
    if !named.is_null() {
        facts["named"] = named.clone();
    }
    if hook.handler == "deliver" {
        facts["file"] = event["file"].clone();
        if let Some(files) = event.get("files") {
            facts["files"] = files.clone();
        }
        facts["prompt"] = event["prompt"].clone();
        // A search the model ran, which the hook may answer from verified evidence.
        facts["pattern"] = event["pattern"].clone();
        for key in ["searchPaths", "commandDirectory", "powershell"] {
            if let Some(value) = event.get(key) {
                facts[key] = value.clone();
            }
        }
        for key in ["toolCall", "subagent"] {
            if let Some(value) = event.get(key) {
                facts[key] = value.clone();
            }
        }
        if let Some(call) = event.get("call") {
            facts["call"] = call.clone();
        }
        if event["tool"] == "shell" {
            facts["command"] = event["command"].clone();
        }
        if let Some(run) = event.get("testRun") {
            facts["testRun"] = run.clone();
        }
        if let Some(answers) = event.get("answers") {
            facts["answers"] = answers.clone();
        }
        if event["stopActive"] == true {
            facts["stopActive"] = json!(true);
        }
        if event["cleared"] == true {
            facts["cleared"] = json!(true);
        }
        if event["resumed"] == true {
            facts["resumed"] = json!(true);
        }
    }
    facts
}

/// The context text a host receives; skill names use the host's native separator.
fn render(context: &Value, host: &str) -> String {
    let data = &context["data"];
    // Resumed records that carry the scope's standards say they still apply.
    let in_force = if data.get("standards").is_some() {
        text::IN_FORCE.text()
    } else {
        ""
    };
    match context["kind"].as_str() {
        _ if context.is_string() => context.as_str().unwrap().to_string(),
        Some("routing") => {
            let plugin = plugin_names(host);
            let skill = |name: &str| craft_engine::skills::host_name(name, plugin);
            let hint =
                craft_engine::delivery::hint_lines(&craft_engine::delivery::shown(context), &skill);
            text::ROUTING.render(&[("hint", &hint)])
        }
        Some("answer") if data.get("indexing").is_some() => text::INDEXING.text().to_string(),
        Some("answer") => text::ANSWER.render(&[("answer", &data.to_string())]),
        Some("resume") => {
            text::RESUME.render(&[("in-force", in_force), ("records", &data.to_string())])
        }
        Some("checkpoint") => {
            text::CHECKPOINT.render(&[("in-force", in_force), ("checkpoint", &data.to_string())])
        }
        Some("services") => text::SERVICES.render(&[("services", &data.to_string())]),
        Some("preserve") => text::PRESERVE.render(&[]),
        Some("unavailable") => {
            text::UNAVAILABLE.render(&[("reason", data.as_str().unwrap_or_default())])
        }
        _ => String::new(),
    }
}

/// The task and the files of a plan drift, as its line names them.
pub(crate) fn drift_fields(found: &Value) -> (String, String) {
    let mut files: Vec<String> = found["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file.as_str().map(str::to_owned))
        .collect();
    if let Some(more) = found["more"].as_u64().filter(|more| *more > 0) {
        files.push(format!("{more} more"));
    }
    (
        found["task"].as_str().unwrap_or_default().to_owned(),
        files.join(", "),
    )
}

/// Names of the context pieces whose delivery a session counts.
pub(crate) const ANSWER: &str = "lookup answer";
pub(crate) const ROUTING: &str = "routing hints";
pub(crate) const RESUME: &str = "task records";
pub(crate) const CHECKPOINT: &str = "checkpoint";
pub(crate) const STANDARDS: &str = "standards findings";
pub(crate) const TESTS: &str = "test evidence";
pub(crate) const HOOK_GAP: &str = "hook gap";
pub(crate) const TICKET: &str = "ticket intake";
pub(crate) const WORK: &str = "work intake";
const REVIEWED: &str = "review coverage";
pub(crate) const KEPT_RULES: &str = "kept rules";
pub(crate) const SCOPE_STANDARDS: &str = "scope standards";
pub(crate) const SESSION_DECISIONS: &str = "session decisions";
pub(crate) const DECISION_CUE: &str = "decision cue";
pub(crate) const PLAN_DRIFT: &str = "plan drift";

/// The parts of the start text a resumed session need not be given twice. A bound task's
/// records and a checkpoint are not among them: they are what a resume continues from.
const START_SECTIONS: &[&str] = &[
    "session identity",
    "unfinished tasks of earlier sessions",
    "planning evidence of earlier sessions",
    "open work plans",
    "service map",
    KEPT_RULES,
    SESSION_DECISIONS,
    SCOPE_STANDARDS,
    "undeclared conventions",
    "altered runtime",
    HOOK_GAP,
    "service setup",
];

/// Whether `host` reopens a session with the conversation it had, hook context included.
pub(crate) fn resume_keeps_context(host: &str) -> bool {
    mapping(host, "session-start").is_some_and(|m| m["resumeKeepsContext"] == true)
}

/// The start section the standards of a session's scope would be, with its text's identity.
pub(crate) fn scope_section(pinned: &[Value]) -> Option<(&'static str, String)> {
    let piece = pieces(&json!({"scopeStandards": pinned}), "")
        .into_iter()
        .next()
        .filter(|_| !pinned.is_empty())?;
    let key = craft_engine::session::delivered::section_key(&piece.text);
    Some((piece.name, key))
}

/// The host session identity, then what earlier sessions left that it may adopt: each a
/// piece of its own, so a long list never costs the identity.
fn session_pieces(session: &Value, pieces: &mut Vec<Piece>) {
    let identity = json!({"id": session["id"], "task": session["task"]});
    let craft = session["craft"].as_str().map_or(String::new(), |launcher| {
        text::LAUNCHER.render(&[("launcher", launcher)])
    });
    let mut push = |name, rank, text| pieces.push(Piece { name, rank, text });
    push(
        "session identity",
        0,
        text::SESSION.render(&[("identity", &identity.to_string()), ("launcher", &craft)]),
    );
    if let Some(handoff) = session.get("handoff") {
        push(
            "unfinished tasks of earlier sessions",
            6,
            text::HANDOFF.render(&[("handoff", &handoff.to_string())]),
        );
    }
    if let Some(planning) = session.get("planning") {
        push(
            "planning evidence of earlier sessions",
            7,
            text::PLANNING.render(&[("planning", &planning.to_string())]),
        );
    }
    if let Some(plans) = session.get("plans") {
        push(
            "open work plans",
            5,
            text::PLANS.render(&[("plans", &plans.to_string())]),
        );
    }
}

/// A decision's context in the pieces a host is given, in the order it reads them. What the
/// model must not lose ranks lowest: who the session is, the task it resumes, a test run that
/// ran nothing; lists of what earlier sessions left rank highest and go first.
fn pieces(result: &Value, host: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    if let Some(session) = result.get("session") {
        session_pieces(session, &mut pieces);
    }
    if let Some(context) = result.get("context") {
        let (name, rank) = match context["kind"].as_str() {
            Some("resume") => (RESUME, 1),
            Some("answer") => (ANSWER, 2),
            Some("routing") => (ROUTING, 3),
            Some("checkpoint") => (CHECKPOINT, 3),
            Some("services") => ("service map", 6),
            _ => ("context note", 1),
        };
        pieces.push(Piece {
            name,
            rank,
            text: render(context, host),
        });
    }
    let mut push = |name, rank, text| pieces.push(Piece { name, rank, text });
    // The rules the user kept are what they said; they outlast every other piece.
    if let Some(rules) = result.get("keptRules") {
        push(
            KEPT_RULES,
            0,
            text::KEPT_RULES.render(&[("rules", &rules.to_string())]),
        );
    }
    // Decisions of a session with no task bound come back as the user or agent made them.
    if let Some(found) = result.get("sessionDecisions") {
        push(
            SESSION_DECISIONS,
            1,
            text::SESSION_DECISIONS.render(&[("decisions", &found.to_string())]),
        );
    }
    if let Some(cue) = result.get("decisionCue") {
        push(
            DECISION_CUE,
            2,
            text::DECISION_CUE.render(&[("command", cue["command"].as_str().unwrap_or_default())]),
        );
    }
    if let Some(found) = result.get("planDrift") {
        let (task, files) = drift_fields(found);
        push(
            PLAN_DRIFT,
            2,
            text::PLAN_DRIFT.render(&[("task", &task), ("files", &files)]),
        );
    }
    if let Some(found) = result.get("scopeStandards") {
        push(
            SCOPE_STANDARDS,
            1,
            text::SCOPE_STANDARDS.render(&[("standards", &found.to_string())]),
        );
    }
    if let Some(found) = result.get("standards") {
        push(STANDARDS, 2, standards_line(found));
    }
    if let Some(delegation) = result.get("delegation") {
        push("delegated standards", 2, delegation_line(delegation));
    }
    if let Some(run) = result.get("tests") {
        push(TESTS, 1, tests_line(run));
    }
    if let Some(offer) = result.get("conventions") {
        push("undeclared conventions", 6, conventions_line(offer));
    }
    if let Some(line) = result["alteredRuntime"].as_str() {
        let text = text::ALTERED_RUNTIME.render(&[("notice", line)]);
        push("altered runtime", 4, text);
    }
    if let Some(found) = result.get("hookGap") {
        push(HOOK_GAP, 4, hook_gap_line(found));
    }
    if let Some(offer) = result.get("serviceSetup") {
        push("service setup", 6, service_setup_line(offer));
    }
    if let Some(intake) = result.get("ticket") {
        match intake.get("command") {
            Some(_) => push(TICKET, 1, ticket_line(intake)),
            None => push(TICKET, 1, ticket_read_line(intake)),
        }
    }
    if let Some(offer) = result.get("work") {
        push(WORK, 1, work_line(offer));
    }
    if let Some(line) = result["uncovered"].as_str() {
        push(REVIEWED, 1, line.to_owned());
    }
    for piece in &mut pieces {
        if let std::borrow::Cow::Owned(text) = crate::launched(&piece.text) {
            piece.text = text;
        }
    }
    // A resumed session holds what its record says it was given; only a changed part is new.
    if let Some(held) = result["heldSections"].as_object() {
        pieces.retain(|piece| {
            !START_SECTIONS.contains(&piece.name)
                || held.get(piece.name).and_then(Value::as_str)
                    != Some(craft_engine::session::delivered::section_key(&piece.text).as_str())
        });
    }
    pieces
}

/// Declared standards the file or commit just written does not meet.
fn standards_line(found: &Value) -> String {
    text::STANDARDS.render(&[("found", &found.to_string())])
}

/// Standards read from the project's own files, in effect while it declares none.
fn conventions_line(offer: &Value) -> String {
    text::CONVENTIONS.render(&[("offer", &offer.to_string())])
}

/// A service setup this machine's facts support and the project has not configured.
fn service_setup_line(offer: &Value) -> String {
    text::SERVICE_SETUP.render(&[("notice", offer["line"].as_str().unwrap_or_default())])
}

/// Earlier host sessions here that ran without Craft's hooks; the user may not see the notice.
fn hook_gap_line(found: &Value) -> String {
    text::HOOK_GAP.render(&[("notice", &craft_engine::hook_gap::line(found))])
}

/// A request about a ticket that changes no code: how to read it, and no delivery choice.
fn ticket_read_line(intake: &Value) -> String {
    let text = |field: &str| intake[field].as_str().unwrap_or_default().to_owned();
    text::TICKET_READ.render(&[("reference", &text("reference")), ("read", &text("read"))])
}

/// Work that starts from a ticket: the command that decides how it is delivered.
fn ticket_line(intake: &Value) -> String {
    let text = |field: &str| intake[field].as_str().unwrap_or_default().to_owned();
    // With the tracker's read, the agent states only what the read and Git cannot show.
    let facts = if intake["read"].as_str().is_some_and(|read| !read.is_empty()) {
        "what the read and Git cannot show: how many open questions it leaves, and files or contracts the work changes beyond those the ticket names; Craft takes its labels, state and listed acceptance criteria from the read and the files it names from Git"
    } else {
        "its facts: whether its acceptance criteria are clear, unclear or missing, how many open questions it leaves, its labels and those files"
    };
    text::TICKET.render(&[
        ("reference", &text("reference")),
        ("read", &text("read")),
        ("command", &text("command")),
        ("facts", facts),
    ])
}

/// Work no ticket names: the command that decides how it is delivered.
fn work_line(offer: &Value) -> String {
    text::WORK.render(&[
        (
            "why",
            offer["why"]
                .as_str()
                .unwrap_or("no ticket is recorded for this work"),
        ),
        ("command", offer["command"].as_str().unwrap_or_default()),
    ])
}

/// A test run that exited cleanly without running a test.
fn tests_line(run: &Value) -> String {
    let summary = json!({
        "runner": run["runner"], "reason": run["reason"], "executed": run["executed"],
        "skipped": run["skipped"], "command": run["command"],
    });
    text::TESTS.render(&[("summary", &summary.to_string())])
}

/// The standards a worker the host started inherits from the session that delegated to it.
fn delegation_line(delegation: &Value) -> String {
    text::DELEGATION.render(&[("delegation", &delegation.to_string())])
}

/// The stop summary a held stop gives the model as the reason to continue: one line per
/// finding and per review item, readable by the model and by the user the host shows it to.
fn stop_line(summary: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut lines = Vec::new();
    for finding in summary["findings"].as_array().into_iter().flatten() {
        let mut place = text(&finding["file"]);
        if let Some(line) = finding["line"].as_u64() {
            place = format!("{place}:{line}");
        }
        let id = text(&finding["rule"]);
        let mut rule = match finding["standard"].as_str() {
            Some(standard) if standard != id => format!("{standard} {id}"),
            _ => id,
        };
        if let Some(severity) = finding["severity"].as_str() {
            rule = format!("{rule} ({severity})");
        }
        lines.push(format!("- {place} {rule}: {}", text(&finding["message"])));
    }
    if let Some(more) = summary["more"].as_u64() {
        lines.push(format!("- {more} more findings not listed"));
    }
    for item in summary["review"].as_array().into_iter().flatten() {
        let mut parts: Vec<String> = item["summary"]
            .as_str()
            .map(str::to_owned)
            .into_iter()
            .collect();
        let checklist: Vec<String> = item["checklist"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect();
        if !checklist.is_empty() {
            parts.push(checklist.join("; "));
        }
        let mut line = format!("- {}: {}", text(&item["id"]), parts.join(" — "));
        if let Some(run) = item["run"]["command"].as_str() {
            let args: Vec<String> = item["run"]["args"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect();
            line = format!(
                "{line}; run `{}`",
                [vec![run.to_owned()], args].concat().join(" ")
            );
        }
        for source in ["file", "folder"] {
            if let Some(reference) = item[source].as_str() {
                line = format!("{line} (see {reference})");
            }
        }
        lines.push(line);
    }
    let waiting = &summary["approval"];
    if let Some(files) = waiting["files"].as_array() {
        let files: Vec<String> = files.iter().map(text).collect();
        lines.push(format!(
            "- {} changed while edits wait for approval ({}). Tell the user these changed before they approved the plan. {}",
            files.join(", "),
            text(&waiting["why"]),
            text(&waiting["next"])
        ));
    }
    let record = &summary["changeRecord"];
    lines.extend(change_record_lines(record));
    let count = summary["findings"].as_array().map_or(0, Vec::len)
        + summary["more"].as_u64().unwrap_or(0) as usize
        + summary["review"].as_array().map_or(0, Vec::len)
        + usize::from(waiting.is_object())
        + usize::from(record.is_object());
    text::STOP.render(&[
        ("count", &count.to_string()),
        ("items", if count == 1 { "item" } else { "items" }),
        ("lines", &lines.join("\n")),
    ])
}

/// Why one unmet step of a change record is unmet, in words.
fn unmet_reason(step: &Value) -> &'static str {
    match (step["kind"].as_str(), step["state"].as_str()) {
        (Some("approval"), Some("missing")) => "the plan has no recorded approval",
        (Some("approval"), Some("stale")) => "the plan changed since it was approved",
        (Some("review"), Some("missing")) => "no review of the whole change was recorded",
        (Some("review"), Some("stale")) => "the recorded review saw an earlier revision",
        (Some("review"), Some("failed")) => {
            "a review requested changes; once fixed, a review of the whole change has to name each open finding under `resolved`"
        }
        (Some("conflict"), _) => "a required constraint is not accepted or conflicts",
        (Some("decision"), _) => "the decision is still open",
        (Some("attempt"), _) => "a failed or blocked attempt has no later pass",
        (Some("tests"), Some("failed")) => "Craft saw the tests of this tree fail",
        (Some("tests"), _) => "the session's test runs could not be read",
        (_, Some("missing")) if step["leftOut"].is_object() => {
            "the last run left out changed files it covers; run `craft check` without --file"
        }
        (_, Some("missing")) => "no run on this change",
        (_, Some("stale")) => "it ran on an earlier revision; run it on this one",
        (_, Some("failed")) => "it failed on the current revision",
        (_, Some("contradicted")) => "Craft observed a result other than the one reported",
        (_, Some("unknown")) if step["basis"] == "reported" => {
            "reported by the agent; Craft observed nothing that confirms it"
        }
        (_, Some("not-applicable")) => {
            "judged not applicable; make it optional in the contract if that stands"
        }
        _ => "Craft cannot tell whether its evidence is current",
    }
}

const REVIEW_RECORDING: &str = "- To record a review, also after the task is complete: commit the change, run `craft review-prepare --base <ref> --head HEAD --output <snapshot> --session <id>`, review it, then `craft review-check --snapshot <snapshot> --review <result> --session <id>`. `<ref>` is the commit the session began on (`from` in `craft acceptance-view --view change --session <id>`) or an earlier one: a review of less of the change does not count. In a workspace, each changed repository needs its own (`review-prepare --root <repository>`).";

/// The lines a stop or a completion says of a change record's unmet steps.
pub(crate) fn change_record_lines(record: &Value) -> Vec<String> {
    let Some(steps) = record["steps"].as_array() else {
        return Vec::new();
    };
    let said = |value: &Value| value.as_str().unwrap_or("?").to_owned();
    let named: Vec<String> = steps
        .iter()
        .map(|step| {
            let mut name = said(&step["id"]);
            if let Some(required) = step["requiredBy"].as_str() {
                name = format!("{name}, required by {required}");
            }
            format!("{name}: {} — {}", said(&step["state"]), unmet_reason(step))
        })
        .collect();
    let mut lines = Vec::new();
    let unread: Vec<String> = record["unread"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|record| *record != "changed-files")
        .map(said)
        .collect();
    let every = record["unread"].as_array().map_or(0, Vec::len);
    if every > unread.len() {
        lines.push(
            "- change record: the list of changed files is incomplete (Git could not give it, or it is too long); a step that may cover a file left out is unknown, not met"
                .into(),
        );
    }
    if !unread.is_empty() {
        lines.push(format!(
            "- change record: Craft could not read {}; what they hold is unknown, not met",
            unread.join(", ")
        ));
    }
    // How a review is recorded: a task step records none, and a completed task takes no steps.
    if steps.iter().any(|step| {
        step["kind"] == "review" && (step["state"] == "missing" || step["state"] == "stale")
    }) {
        lines.push(REVIEW_RECORDING.into());
    }
    let overstated = record["overstated"] == true;
    if named.is_empty() {
        // Only a waiting approval is left out of the steps, where the caller named it.
        if overstated {
            lines.push(
                "- The task was reported complete while its plan waits for approval: correct the report."
                    .into(),
            );
        }
        return lines;
    }
    // One line, so output cut to its last lines never says "unmet" without the names.
    let more = record["more"].as_u64().unwrap_or(0);
    let count = named.len() as u64 + more;
    let mut line = format!(
        "- {}{count} of the steps the project requires {} not met: {}",
        if overstated {
            "The task was reported complete while "
        } else {
            "change record: "
        },
        if count == 1 { "is" } else { "are" },
        named.join("; ")
    );
    if more > 0 {
        line.push_str(&format!(
            "; and {more} more, listed by `craft acceptance-view --view change --session <id>`"
        ));
    }
    if overstated {
        line.push_str(". Meet them or correct the report.");
    }
    lines.push(line);
    lines
}

/// Whether `host` can hold a stop and continue the turn with a reason.
pub(crate) fn continues_turn(host: &str) -> bool {
    mapping(host, "turn-end").is_some_and(|m| m["continue"] == true)
}

/// Whether `host` reports every tool call that writes a file before and after it runs, so a
/// stop can tell the files the session wrote from those another session or a person wrote
/// in the same checkout meanwhile.
pub(crate) fn attributes_writes(host: &str) -> bool {
    mapping(host, "turn-end").is_some_and(|m| m["attributeWrites"] == true)
}

/// What a decision gives the host at one event, within the host's output ceiling.
pub(crate) struct Shaped {
    /// The context text; empty where the host shows none at this event or the call is denied.
    pub context: String,
    /// Names of the context pieces delivered and of those left out to fit.
    pub kept: Vec<&'static str>,
    pub dropped: Vec<&'static str>,
    /// The start sections of this output, with the identity of the text of those delivered
    /// whole.
    pub sections: Vec<(&'static str, Option<String>)>,
    /// The one piece left was cut to fit.
    pub truncated: bool,
    /// The reason a held stop continues the turn with.
    pub stop: Option<String>,
}

impl Shaped {
    /// Bytes the model receives from this hook answer.
    pub fn bytes(&self) -> usize {
        self.context.len() + self.stop.as_ref().map_or(0, String::len)
    }
}

/// The context and stop reason `result` gives `host` at `lifecycle`.
pub(crate) fn shaped(result: &Value, host: &str, lifecycle: &str) -> Shaped {
    let mut shaped = Shaped {
        context: String::new(),
        kept: Vec::new(),
        dropped: Vec::new(),
        sections: Vec::new(),
        truncated: false,
        stop: None,
    };
    let Some(mapping) = mapping(host, lifecycle) else {
        return shaped;
    };
    let denied = result["decision"] == "deny" && mapping["deny"] == true;
    if carries_context(&mapping) && !denied {
        let pieces = pieces(result, host);
        let named: Vec<&'static str> = pieces
            .iter()
            .filter(|piece| !piece.text.is_empty())
            .map(|piece| piece.name)
            .collect();
        let sections: Vec<(&'static str, String)> = pieces
            .iter()
            .filter(|piece| !piece.text.is_empty() && START_SECTIONS.contains(&piece.name))
            .map(|piece| {
                (
                    piece.name,
                    craft_engine::session::delivered::section_key(&piece.text),
                )
            })
            .collect();
        let notice = result["notice"]
            .as_str()
            .filter(|_| mapping["notice"] == true);
        let fitted = budget::fit(pieces, ceiling(host, notice));
        shaped.kept = named
            .into_iter()
            .filter(|name| !fitted.dropped.contains(name))
            .collect();
        shaped.truncated = fitted.truncated;
        shaped.sections = sections
            .into_iter()
            .map(|(name, key)| {
                let whole = !fitted.truncated && !fitted.dropped.contains(&name);
                (name, whole.then_some(key))
            })
            .collect();
        shaped.context = fitted.text;
        shaped.dropped = fitted.dropped;
    }
    if let Some(summary) = result
        .get("stop")
        .filter(|_| lifecycle == "turn-end" && mapping["continue"] == true && !denied)
    {
        let piece = Piece {
            name: "stop review",
            rank: 0,
            text: crate::launched(&stop_line(summary)).into_owned(),
        };
        shaped.stop = Some(budget::fit(vec![piece], ceiling(host, None)).text);
    }
    shaped
}

/// The answer of a hook with nothing to say, where the host needs one. Cursor blocks a
/// permission hook whose answer does not match its schema and has no neutral value; it treats
/// `allow` as advisory, so the user's allowlist and approvals still apply. Other hosts keep
/// their own flow on empty output. Antigravity reads `{}` as nothing to add, except before a
/// tool, where it refuses the call on `{}` and keeps its own permission flow on empty output.
fn no_opinion(host: &str, lifecycle: &str) -> Option<Value> {
    match (host, lifecycle) {
        ("cursor", "before-tool") => Some(json!({"permission": "allow"})),
        ("cursor", "before-prompt") => Some(json!({"continue": true})),
        ("antigravity", "before-tool") => None,
        ("antigravity", _) => Some(json!({})),
        _ => None,
    }
}

/// Antigravity's context for the model as one injected system message; a notice is shown to
/// the user beside it as markdown the model does not read.
fn inject_steps(context: &str, notice: Option<&str>) -> Option<Value> {
    if context.is_empty() && notice.is_none() {
        return None;
    }
    let mut message = json!({"systemMessage": context});
    if let Some(notice) = notice {
        message["metadata"] = json!({"user_markdown": notice});
    }
    Some(json!({"injectSteps": [{"systemMessage": message}]}))
}

/// The context held for this model call of the session the payload names, taken so it is
/// given once; `None` without a session or held context.
fn held_context(host: &str, payload: &Value) -> Option<String> {
    let (event, _) = normalized(payload, host, "before-prompt");
    let session = event["session"].as_str().filter(|s| !s.is_empty())?;
    let cwd = crate::project::absolute(event["cwd"].as_str().unwrap_or("."));
    let opened = project_directory(host)
        .map(|directory| crate::project::absolute(&directory))
        .filter(|directory| directory.is_dir());
    let root = crate::project::project_root(opened.as_deref().unwrap_or(&cwd));
    next_call::take(&root, session, ceiling(host, None))
        .ok()
        .flatten()
}

/// The host wire response for a decision.
fn serialize(result: &Value, host: &str, lifecycle: &str) -> Wire {
    let empty = Wire {
        stdout: String::new(),
        stderr: String::new(),
        exit_code: 0,
    };
    let Some(mapping) = mapping(host, lifecycle) else {
        return empty;
    };
    let denied = result["decision"] == "deny" && mapping["deny"] == true;
    // A refusal names the command that clears it; the reason is text, so the launcher is
    // named before it is encoded.
    let reason = &result["reason"]
        .as_str()
        .map_or(Value::Null, |reason| json!(crate::launched(reason)));
    let Shaped { context, stop, .. } = shaped(result, host, lifecycle);
    // Context held for the next model call is not in this answer: the delivery hook kept it.
    let context = if mapping["nextCall"] == true {
        String::new()
    } else {
        context
    };
    // Where the host lets a hook hand a tool call to the user, a rule that asks first waits
    // for the person, who sees why; the model cannot approve it. Antigravity's `force_ask`
    // ignores an earlier "always allow"; Copilot's autopilot refuses an ask. Other hosts
    // refuse the call with the reason.
    if denied && let Some(ask) = asked(result, host, lifecycle) {
        let mut output = match host {
            "antigravity" => json!({"decision": "force_ask", "reason": ask}),
            "copilot" => json!({"permissionDecision": "ask", "permissionDecisionReason": ask}),
            _ => json!({"hookSpecificOutput": {"hookEventName": mapping["name"],
                "permissionDecision": "ask", "permissionDecisionReason": ask}}),
        };
        // What the agent does if the user declines, where the host gives it context here.
        if let (Some(note), true) = (result["askNote"].as_str(), mapping["context"] == true)
            && output["hookSpecificOutput"].is_object()
        {
            output["hookSpecificOutput"]["additionalContext"] = json!(crate::launched(note));
        }
        return Wire {
            stdout: format!("{output}\n"),
            ..empty
        };
    }
    let name = &mapping["name"];
    if let Some(reason) = stop {
        let output = match host {
            "cursor" => json!({"followup_message": reason}),
            "gemini" => json!({"decision": "deny", "reason": reason}),
            "antigravity" | "opencode" => json!({"decision": "continue", "reason": reason}),
            // Continues the turn as feedback, not as a hook error. Context reaches only the
            // model, so the user is shown the same list where the host shows a message.
            _ if mapping["holdAsContext"] == true => {
                let mut output = json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": reason}});
                if mapping["notice"] == true {
                    output["systemMessage"] = json!(reason);
                }
                output
            }
            _ => json!({"decision": "block", "reason": reason}),
        };
        return Wire {
            stdout: format!("{output}\n"),
            ..empty
        };
    }
    let output = match host {
        "cursor" => match lifecycle {
            "before-tool" if denied => {
                Some(json!({"permission": "deny", "user_message": reason, "agent_message": reason}))
            }
            _ => no_opinion(host, lifecycle)
                .or_else(|| (!context.is_empty()).then(|| json!({"additional_context": context}))),
        },
        // Empty output keeps Copilot's own permission flow; Craft grants nothing.
        "copilot" if lifecycle == "before-tool" => denied
            .then(|| json!({"permissionDecision": "deny", "permissionDecisionReason": reason})),
        "copilot" => (!context.is_empty()).then(|| json!({"additionalContext": context})),
        "gemini" | "antigravity" | "opencode" if denied => {
            Some(json!({"decision": "deny", "reason": reason}))
        }
        // Craft's OpenCode plugin adds the context where the event lets it reach the model.
        "opencode" => (!context.is_empty()).then(|| json!({"context": context})),
        "antigravity" => {
            let notice = result["notice"]
                .as_str()
                .filter(|_| mapping["notice"] == true);
            return Wire {
                stdout: inject_steps(&context, notice)
                    .or_else(|| no_opinion(host, lifecycle))
                    .map_or_else(String::new, |o| format!("{o}\n")),
                ..empty
            };
        }
        "gemini" => (!context.is_empty()).then(
            || json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": context}}),
        ),
        _ if denied => Some(
            json!({"hookSpecificOutput": {"hookEventName": name, "permissionDecision": "deny", "permissionDecisionReason": reason}}),
        ),
        _ => (!context.is_empty()).then(
            || json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": context}}),
        ),
    };
    // One line for the user on what Craft did, where the host shows a hook's message.
    let notice = result["notice"]
        .as_str()
        .filter(|_| mapping["notice"] == true);
    let output = match (output, notice) {
        (Some(mut output), Some(notice)) => {
            output["systemMessage"] = json!(notice);
            Some(output)
        }
        (None, Some(notice)) => Some(json!({"systemMessage": notice})),
        (output, None) => output,
    };
    Wire {
        stdout: output.map_or_else(String::new, |o| format!("{o}\n")),
        ..empty
    }
}

/// A later model call of a turn whose host runs the prompt hook before each one (Antigravity):
/// not the user's prompt.
fn repeated_invocation(hook: &Hook, payload: &Value) -> bool {
    mapping(&hook.host, &hook.lifecycle).is_some_and(|m| m["firstInvocation"] == true)
        && payload["invocationNum"].as_u64().is_some_and(|n| n > 0)
}

/// The facts the native handler decides on for one host payload: the event read from it,
/// delivery's test run and plan answers, projected for the handler as `craft hook` passes them.
fn hook_facts(hook: &Hook, payload: &Value, status: &str) -> Value {
    let (mut event, named) = normalized(payload, &hook.host, &hook.lifecycle);
    if status != "complete" {
        // Unread input whose tool is unknown may be a shell command: a shell policy judges it.
        if payload
            .get("tool_name")
            .or(payload.get("toolName"))
            .or(payload.get("toolCall"))
            .is_none()
        {
            event["tool"] = json!("shell");
        }
        // Hosts start a hook in the project; without a stated directory, that is where it is.
        if event["cwd"].is_null()
            && let Ok(directory) = std::env::current_dir()
        {
            event["cwd"] = json!(directory.to_string_lossy());
        }
    }
    // Only delivery records test runs; other packages' hooks do not read the result.
    if hook.handler == "deliver"
        && event["tool"] == "shell"
        && let Some(verdict) = event["command"]
            .as_str()
            .and_then(|command| test_run(payload, &hook.host, &hook.lifecycle, command))
    {
        event["testRun"] = verdict;
    }
    // Only delivery reads the user's answer to the host's own plan approval question.
    if hook.handler == "deliver"
        && hook.lifecycle == "after-tool"
        && let Some(tool) = host_path(&hook.host, "approval")
        && first(payload, &["tool_name", "toolName"]).and_then(Value::as_str) == Some(&tool)
        && let Some(answers) = answers(payload)
    {
        event["answers"] = answers;
    }
    if hook.handler == "deliver" && hook.lifecycle == "before-tool" {
        // Claude names the subagent a hook ran in: what it reads is not the session's pickup.
        if payload["agent_id"].is_string() {
            event["subagent"] = json!(true);
        }
        // A tool that is no shell, edit or file read may be a tracker's.
        let call = &payload["toolCall"];
        let name = first(payload, &["tool_name", "toolName"]).or_else(|| call.get("name"));
        let input = first(payload, &["tool_input", "toolArgs"]).or_else(|| call.get("args"));
        if let (Some(Value::String(name)), Some(Value::Object(input))) = (name, input)
            && !matches!(event["tool"].as_str(), Some("shell" | "edit"))
            && event.get("file").is_none()
            && event.get("pattern").is_none()
        {
            let short: serde_json::Map<String, Value> = input
                .iter()
                .filter(|(_, value)| {
                    value.is_u64() || value.as_str().is_some_and(|text| js_length(text) <= 512)
                })
                .take(16)
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            event["toolCall"] = json!({"tool": name, "input": short});
        }
    }
    facts(hook, &event, &named, status)
}

/// Run one hook event. The export is posted after the wire output is ready.
pub fn run(args: &[String], input: &mut dyn Read) -> (Wire, Option<Value>) {
    let hook = match arguments(args) {
        Ok(hook) => hook,
        Err(message) => {
            return (
                Wire {
                    stdout: String::new(),
                    stderr: format!("{message}\n"),
                    exit_code: 1,
                },
                None,
            );
        }
    };
    let (payload, status, input_error) = read_payload(input);
    let payload = host_payload(&hook.host, payload);
    let observational = hook.handler == "observe";
    let enforcement = hook.shell && precedes_command(&hook.lifecycle);
    // Antigravity runs its prompt hook before every model call of a turn; only the first is
    // the user's prompt, and context given again would stay in the conversation twice. A
    // later call gives the model what the delivery hook held at the tool calls before it.
    if repeated_invocation(&hook, &payload) {
        let held = (hook.handler == "deliver")
            .then(|| held_context(&hook.host, &payload))
            .flatten();
        let answer = held
            .and_then(|context| inject_steps(&context, None))
            .or_else(|| no_opinion(&hook.host, &hook.lifecycle));
        return (
            Wire {
                stdout: answer.map_or_else(String::new, |a| format!("{a}\n")),
                stderr: String::new(),
                exit_code: 0,
            },
            None,
        );
    }
    let mut result = host::run(&hook_facts(&hook, &payload, status)).unwrap_or_else(|message| {
        // Without a runtime decision, shell enforcement still fails closed and delivery says why.
        if enforcement {
            craft_engine::delivery::failure(true, &message)
        } else if observational {
            json!({"decision": "allow"})
        } else {
            craft_engine::delivery::failure(false, &message)
        }
    });
    let export = result
        .as_object_mut()
        .and_then(|r| r.remove("export"))
        .filter(|e| !e.is_null());
    // Unread input that no policy denied leaves the event to the host: a context handler stays
    // advisory, and the failure is in telemetry, not in front of the user.
    if let Some(error) =
        input_error.filter(|_| enforcement && !observational && result["decision"] != "deny")
    {
        // A host that ignores a failing hook's exit status is refused in its own format.
        if mapping(&hook.host, &hook.lifecycle).is_some_and(|m| m["exitBlocks"] == false) {
            let denial = json!({"decision": "deny", "reason": format!("Policy could not be evaluated: {error}")});
            let mut wire = serialize(&denial, &hook.host, &hook.lifecycle);
            wire.stderr = format!("{error}\n");
            return (wire, export);
        }
        return (
            Wire {
                stdout: String::new(),
                stderr: format!("{error}\n"),
                exit_code: 1,
            },
            export,
        );
    }
    // An observing hook has no opinion, unless the safety policy refused the command.
    if observational && result["decision"] != "deny" {
        let answer = mapping(&hook.host, &hook.lifecycle)
            .and_then(|_| no_opinion(&hook.host, &hook.lifecycle));
        return (
            Wire {
                stdout: answer.map_or_else(String::new, |a| format!("{a}\n")),
                stderr: String::new(),
                exit_code: 0,
            },
            export,
        );
    }
    let mut wire = serialize(&result, &hook.host, &hook.lifecycle);
    if let Some(warning) = result["warning"].as_str() {
        wire.stderr.push_str(&format!("{warning}\n"));
    }
    (wire, export)
}

/// The `craft hook` process: write the wire response, then post the telemetry export.
pub fn main(args: &[String]) -> i32 {
    crate::ticket::read_environment();
    let (wire, export) = run(args, &mut std::io::stdin().lock());
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(wire.stdout.as_bytes());
    let _ = stdout.flush();
    let _ = std::io::stderr().write_all(wire.stderr.as_bytes());
    Recorder::deliver(export);
    wire.exit_code
}

#[cfg(test)]
mod tests;
