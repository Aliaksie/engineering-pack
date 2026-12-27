//! Context delivery hooks: lifecycle facts → routing hints, checkpoints, service metadata and
//! workspace housekeeping, with identical routing hints suppressed under one locked step.
use crate::checkpoint;
use crate::failure::Failure;
use crate::project;
use crate::scratch::{self, Action};
use crate::session::{active_task, read_record};
use crate::telemetry::{Operation, Recorder, now_ms};
use craft_engine::delivery::{self, answer};
use craft_engine::session::delivered::{self, Checked, Delivery};
use craft_engine::session::restore;
use craft_engine::{hash, identity, routing, standards};
use craft_platform::repository::{snapshot::Reading, worktree};
use craft_platform::{state, telemetry::uuid};
use serde_json::{Map, Value, json};
use std::path::{Component, Path, PathBuf};

mod next_step;

const HINT_BYTES: usize = 4096;
const INTENT_BYTES: usize = 16384;

/// One delivery hook event, in host-neutral facts.
pub struct Event<'a> {
    pub root: &'a Path,
    pub cwd: &'a Path,
    pub host: &'a str,
    /// The package whose hook this is.
    pub package: Option<&'a str>,
    pub lifecycle: &'a str,
    pub session: Option<&'a str>,
    /// The tool's kind: `shell`, `edit`, `read` or `other`.
    pub tool: &'a str,
    /// The tool writes a file.
    pub edit: bool,
    /// This tool hook delivers an edit's context on the host.
    pub edit_context: bool,
    pub file: Option<&'a str>,
    /// Every file the edit writes, when it writes several (a patch); includes `file`.
    pub files: &'a [&'a str],
    pub prompt: Option<&'a str>,
    /// A search tool's pattern and a shell tool's command, for a search the model ran.
    pub pattern: Option<&'a str>,
    pub command: Option<&'a str>,
    /// The files or folders a search tool reads, when it names any; empty when Craft cannot
    /// tell.
    pub search_paths: Option<&'a [&'a str]>,
    /// The folder a shell tool runs its command in, when the call names one: `Some(None)` when
    /// Craft cannot read it.
    pub command_directory: Option<Option<&'a str>>,
    /// Whether a shell tool's command is PowerShell's.
    pub powershell: bool,
    /// The host's id of the tool call, when it gives one.
    pub call: Option<&'a str>,
    /// A tool call that may be a tracker's: `{tool, input}`.
    pub tool_call: &'a Value,
    /// The call is a subagent's.
    pub subagent: bool,
    /// A file or search filter the tool call names that reaches secret files by a built-in name.
    pub secret: Option<&'a str>,
    /// What the call names otherwise, for the secret-file patterns a layer declares.
    pub named: &'a crate::hook::safety::Named<'a>,
    pub context_supported: bool,
    /// The host is continuing a stop a hook already held.
    pub stop_active: bool,
    /// The session started by clearing another one in this worktree.
    pub cleared: bool,
    /// The host reopened an earlier session.
    pub resumed: bool,
    /// The runner's verdict on a test command the host just ran.
    pub test_run: Option<&'a Value>,
    /// The questions the host's approval tool asked and the user's answers.
    pub answers: Option<&'a Value>,
}

/// The project-relative form of a tool path, resolved against the hook's working
/// directory; `None` outside the project, `Some("")` for no file.
fn project_file(root: &Path, cwd: &Path, file: Option<&str>) -> Option<String> {
    let Some(file) = file.filter(|f| !f.is_empty()) else {
        return Some(String::new());
    };
    let mut resolved = PathBuf::new();
    for component in cwd.join(file).components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            other => resolved.push(other),
        }
    }
    let relative = resolved.strip_prefix(root).ok()?;
    let parts: Vec<_> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
    Some(parts.join("/"))
}

/// The places a search the model ran reads, as root-relative lookup scopes, when every one
/// lies in the project's own checkout: below its root and in no checkout nested there, such
/// as a worktree. This checkout's index knows nothing of a sibling worktree, another
/// repository or a nested one, and a path it shares with them would cite this checkout's
/// lines, so a search there, or one whose places Craft cannot tell, gets `None`. A search of
/// the whole root gets no scope. A place the shell expands from a pattern (`src/*.rs`) is
/// scoped to the folder before its first pattern character.
fn search_scope(event: &Event) -> Option<Vec<String>> {
    let places = match (event.pattern.filter(|p| !p.is_empty()), event.command) {
        (Some(_), _) => match event.search_paths {
            None => Some(vec![".".to_string()]),
            Some([]) => None,
            Some(paths) => Some(paths.iter().map(|path| path.to_string()).collect()),
        },
        // A command's places start in the folder the host runs it in.
        (None, Some(command)) => match event.command_directory {
            Some(None) => None,
            folder => answer::search_places_in(command, event.powershell).map(|places| {
                places
                    .iter()
                    .map(|place| match folder.flatten() {
                        Some(folder) => {
                            Path::new(folder).join(place).to_string_lossy().into_owned()
                        }
                        None => place.clone(),
                    })
                    .collect()
            }),
        },
        (None, None) => None,
    };
    let root = state::physical(event.root).ok()?;
    let cwd = physical_place(event.cwd);
    let mut scopes = Vec::new();
    for place in places? {
        let place = unexpanded(&place);
        let relative = {
            // As the file system spells it: a short (8.3) name, a letter case or a Windows
            // verbatim prefix must not move a place out of the root. `..` leaves the folder
            // the path so far resolves to, as the search reads it, so a link followed by `..`
            // is judged where it leads.
            let mut resolved = PathBuf::new();
            for component in cwd.join(place).components() {
                match component {
                    Component::ParentDir => {
                        resolved = physical_place(&resolved);
                        resolved.pop();
                    }
                    Component::CurDir => {}
                    other => resolved.push(other),
                }
            }
            let resolved = physical_place(&resolved);
            let relative = resolved.strip_prefix(&root).ok()?.to_path_buf();
            let mut folder = root.clone();
            let own = relative.components().all(|part| {
                folder.push(part);
                !folder.join(".git").exists()
            });
            own.then_some(relative)?
        };
        let parts: Vec<_> = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        scopes.push(parts.join("/"));
    }
    scopes.sort_unstable();
    scopes.dedup();
    // A search of the root reads everything, and more places than a lookup takes, or a name
    // a lookup scope cannot spell (a backslash outside Windows), are read as the whole root
    // too: no narrower scope.
    if scopes
        .iter()
        .any(|scope| scope.is_empty() || scope.contains('\\'))
        || scopes.len() > SCOPES
    {
        scopes.clear();
    }
    Some(scopes)
}

/// Most scopes one lookup takes.
const SCOPES: usize = 32;

/// `place` up to the component holding the first character a shell or a search tool expands
/// as a pattern; the whole place when it holds none.
fn unexpanded(place: &str) -> String {
    #[cfg(windows)]
    let parts: Vec<&str> = place.split(['/', '\\']).collect();
    #[cfg(not(windows))]
    let parts: Vec<&str> = place.split('/').collect();
    let kept: Vec<&str> = parts
        .iter()
        .take_while(|part| !part.contains(['*', '?', '[', '{']))
        .copied()
        .collect();
    if kept.len() == parts.len() {
        place.to_string()
    } else if kept.is_empty() {
        ".".to_string()
    } else {
        kept.join("/")
    }
}

/// `path` as the file system spells it: its nearest existing ancestor resolved, the rest kept.
fn physical_place(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut rest = Vec::new();
    loop {
        if let Ok(physical) = state::physical(existing) {
            return rest
                .iter()
                .rev()
                .fold(physical, |path, part| path.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Whether an edit writes a file of the project's repository: below the project root, or in
/// any worktree of the same repository. An edit naming no file counts as one.
fn repository_edit(event: &Event) -> bool {
    let named: Vec<&str> = match (event.files, event.file) {
        ([], Some(file)) => vec![file],
        ([], None) => return true,
        (files, _) => files.to_vec(),
    };
    let Ok(root) = state::canonical_root(event.root) else {
        return true;
    };
    let home = |dir: &Path| state::main_checkout(dir).unwrap_or_else(|| dir.to_path_buf());
    let repository = home(&root);
    named.iter().any(|file| {
        if project_file(event.root, event.cwd, Some(file)).is_some_and(|f| !f.is_empty()) {
            return true;
        }
        // The nearest checkout holding the file, read from where Git keeps its records.
        let path = event.cwd.join(file);
        let checkout = path
            .ancestors()
            .skip(1)
            .find(|dir| dir.join(".git").exists())
            .and_then(|dir| state::canonical_root(dir).ok());
        checkout.is_some_and(|dir| dir == root || home(&dir) == repository)
    })
}

/// The commits `command` makes in the project's repository: below the project root or in a
/// worktree of the same repository. A commit whose directory cannot be read counts as one; a
/// commit in another repository, such as a scratch clone, does not.
fn project_commits(event: &Event, command: &str) -> Vec<standards::Commit> {
    project_git(event, command, &|subcommand, _| subcommand == "commit").collect()
}

/// The `git` calls of `command` that `wanted` accepts, in the project's repository.
fn project_git<'a>(
    event: &'a Event,
    command: &str,
    wanted: &dyn Fn(&str, &[&str]) -> bool,
) -> impl Iterator<Item = standards::Commit> + 'a {
    let env = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    standards::git_directories(command, &env, wanted)
        .into_iter()
        .filter(move |commit| match &commit.directory {
            standards::CommitDirectory::Unknown => true,
            standards::CommitDirectory::Changes(changes) => {
                let directory = changes
                    .iter()
                    .fold(event.cwd.to_path_buf(), |directory, change| {
                        directory.join(change)
                    });
                project_directory(event.root, &directory)
            }
        })
}

/// Whether `command` commits in the project's repository.
fn project_commit(event: &Event, command: &str) -> bool {
    !project_commits(event, command).is_empty()
}

/// Whether `command` commits in the project's repository without a `craft check` that must
/// pass first: `craft check --stage commit && git commit` holds itself.
fn unchecked_project_commit(event: &Event, command: &str) -> bool {
    project_commits(event, command)
        .iter()
        .any(|commit| !commit.checked)
}

/// Whether `directory` is the project root, below it, or a checkout of the same repository.
fn project_directory(root: &Path, directory: &Path) -> bool {
    if project_file(root, directory, Some(".")).is_some() {
        return true;
    }
    let (Ok(root), Ok(directory)) = (
        state::canonical_root(root),
        std::fs::canonicalize(directory),
    ) else {
        // A directory that does not exist yet commits nowhere; an unreadable root holds.
        return state::canonical_root(root).is_err();
    };
    if directory.starts_with(&root) {
        return true;
    }
    let home = |dir: &Path| state::main_checkout(dir).unwrap_or_else(|| dir.to_path_buf());
    let checkout = directory
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .and_then(|dir| state::canonical_root(dir).ok());
    checkout.is_some_and(|dir| dir == root || home(&dir) == home(&root))
}

/// The hook decision `{decision, context?, warning?}` for one delivery event.
pub fn run(event: &Event, recorder: &mut Recorder, hook: &Operation) -> Result<Value, Failure> {
    let (settings, ignored) = project::hook_loaded_known(recorder, hook, event.root)?;
    let mut uncovered = None;
    // The project's safety policy speaks first: a refused command gets no routing.
    if crate::hook::precedes_command(event.lifecycle) {
        let secret = crate::hook::safety::secret(&settings, event.secret, event.named);
        let mut refused = match (event.command, secret) {
            (Some(command), _) if !command.is_empty() => {
                crate::hook::safety::decision(&settings, event.host, event.root, event.cwd, command)
            }
            (_, Some(secret)) => {
                crate::hook::safety::read_decision(&settings, event.cwd, event.edit, secret)
            }
            _ => json!({"decision": "allow"}),
        };
        let proposal = crate::hook::safety::proposal(
            event.cwd,
            event.command_directory,
            event.command,
            event.call,
        )
        .filter(|_| refused["outcome"] == "ask");
        refused = crate::hook::safety::unasked(
            refused,
            (event.host, event.lifecycle),
            event.root,
            event.session,
            proposal.as_deref(),
        );
        // Opening a pull request offers its review: with the question a safety rule asks about
        // the command, so the user is asked once, or else before the call. A command a rule
        // forbids stays refused as it was.
        let asks = refused["outcome"] == "ask";
        if let (true, Some(session)) = (
            refused["decision"] != "deny" || asks,
            event
                .session
                .filter(|s| !s.is_empty() && event.lifecycle == "before-tool"),
        ) && let Some(pull) = opened_pull(event, &settings)
        {
            use crate::ticket::review;
            if asks {
                match review::confirmation(event.root, session, event.host, &pull) {
                    Ok(Some(confirmation)) => {
                        // A host that cannot ask refuses the command, and the agent offers
                        // the review before the user runs it.
                        let runs = craft_engine::safety::user_may_run(&refused);
                        for (field, offer) in [
                            ("ask", &confirmation.ask),
                            ("reason", &confirmation.refusal),
                        ] {
                            if field == "reason" && !runs {
                                continue;
                            }
                            let text = refused[field].as_str().unwrap_or_default();
                            refused[field] = json!(format!("{text} {offer}"));
                        }
                        refused["askNote"] = json!(confirmation.note);
                    }
                    Ok(None) => {}
                    Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
                }
            } else {
                match review::hold(event.root, session, event.host, &pull) {
                    Ok(Some(reason)) => {
                        return Ok(
                            json!({"decision": "deny", "rule": "review-offer", "reason": reason}),
                        );
                    }
                    Ok(None) => uncovered = review::uncovered(event.root, session, &pull),
                    Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
                }
            }
        }
        if refused["decision"] == "deny" {
            // Counted for the session summary; an uncounted refusal still refuses. A call
            // the host hands to the user is a question, which the user may approve.
            let asked = crate::hook::asked(&refused, event.host, event.lifecycle).is_some();
            if let Some(session) = event
                .session
                .filter(|s| !asked && !s.is_empty() && delivery::session_records(&settings))
                && crate::hook::delivered::update(event.root, session, |record| {
                    Some(delivered::refusal(record, proposal.as_deref()))
                })
                .is_err()
            {
                recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            }
            return Ok(refused);
        }
        // A command of a loading skill is no tool call: the host shows no context for it and
        // reports no end, so nothing below may count it as one.
        if event.lifecycle == "before-skill-command" {
            return Ok(json!({"decision": "allow"}));
        }
    }
    // Who approves a ticket's plan: this session's hooks run, and an agent shell command
    // that records the approval makes it the agent's report, not the user's own run.
    if let ("before-tool", Some(session)) =
        (event.lifecycle, event.session.filter(|s| !s.is_empty()))
        && crate::ticket::tool_seen(event.root, session, event.host, event.command).is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // The user answered the host's own approval question: the approval of the plan revision
    // it named is recorded as the host observed it.
    if let ("after-tool", Some(session), Some(answers)) = (
        event.lifecycle,
        event.session.filter(|s| !s.is_empty()),
        event.answers,
    ) && (crate::ticket::answered(event.root, session, answers).is_err()
        || crate::ticket::pickup::chosen(event.root, session, answers).is_err()
        || crate::ticket::review::answered(event.root, session, answers).is_err()
        || crate::ticket::heard(event.root, session, false).is_err())
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // Work on an issue the session read waits for the user's delivery choice at its first
    // branch, edit, named shell write or commit.
    if let ("before-tool", Some(session), true) = (
        event.lifecycle,
        event.session.filter(|s| !s.is_empty()),
        craft_engine::ticket::enabled(&settings) && delivery::session_records(&settings),
    ) {
        let read = match event.command.filter(|command| !command.is_empty()) {
            Some(command) => crate::ticket::pickup::reads(&settings, command),
            None => crate::ticket::pickup::tool_read(&settings, event.tool_call).map(|id| vec![id]),
        };
        // What a subagent reads is background until the session itself picks it up.
        if let Some(ids) = read.as_ref().filter(|_| !event.subagent)
            && crate::ticket::pickup::note(event.root, session, ids).is_err()
        {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
        let starting = starts_branch(event);
        if let Some(reason) = crate::ticket::pickup::due(event.root, session, event.host, starting)
            && (starting || changes_project(event, session, read.is_some()))
        {
            return Ok(json!({"decision": "deny", "rule": "plan-question", "reason": reason}));
        }
    }
    // An agent's commit waits for the declared commit-stage checks to pass on its files. A
    // gate that cannot read its facts lets the commit through and says so in telemetry.
    if let ("before-tool", Some(session), Some(command)) = (
        event.lifecycle,
        event.session.filter(|s| !s.is_empty()),
        event.command,
    ) && unchecked_project_commit(event, command)
    {
        match crate::checks::commit_gate(event.root, &settings, session) {
            Ok(Some(held)) => return Ok(held),
            Ok(None) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
    }
    // A ticket the user chose to plan first: edits of the repository's files wait until the
    // user approved its plan as it stands. Files elsewhere, such as the plan's own task list
    // in a scratch folder, and shell commands are not held; a missing record or plan holds
    // nothing.
    if let ("before-tool", true, Some(session)) = (
        event.lifecycle,
        event.edit,
        event.session.filter(|s| !s.is_empty()),
    ) && repository_edit(event)
        && let Some(reason) = crate::ticket::approval_due(event.root, session, event.host)
    {
        return Ok(json!({"decision": "deny", "rule": "plan-approval", "reason": reason}));
    }
    // When the session's tool calls run, so a stop counts only files written meanwhile as its
    // own. A read writes nothing; any other tool may, a subagent's call included.
    if let Some(session) = event.session.filter(|s| !s.is_empty())
        && event.tool != "read"
        && crate::hook::attributes_writes(event.host)
    {
        let recorded = match event.lifecycle {
            "before-tool" => crate::hook::stop_review::tool_started(event.root, session, &settings),
            "after-tool" | "after-tool-failure" => {
                crate::hook::stop_review::tool_finished(event.root, session, &settings)
            }
            _ => Ok(()),
        };
        if recorded.is_err() {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
    }
    // A commit the session's own command makes is its change at the stop; one another session
    // or the user makes in the same checkout is not.
    if let (Some(session), Some(command)) = (event.session.filter(|s| !s.is_empty()), event.command)
        && project_commit(event, command)
    {
        let recorded = match event.lifecycle {
            "before-tool" => {
                crate::hook::stop_review::commit_started(event.root, session, &settings)
            }
            "after-tool" | "after-tool-failure" => {
                crate::hook::stop_review::commit_made(event.root, session, &settings)
            }
            _ => Ok(()),
        };
        if recorded.is_err() {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
        // Evidence a commit of the whole tree carries to the commit's content stays current.
        let carried = match event.lifecycle {
            "before-tool" => crate::change_record::commit_started(event.root, session),
            "after-tool" | "after-tool-failure" => {
                crate::change_record::commit_made(event.root, session)
            }
            _ => Ok(()),
        };
        if carried.is_err() {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
    }
    let mut decision = decide(event, &settings, recorder, hook)?;
    if let Some(line) = uncovered.filter(|_| event.context_supported || event.edit_context) {
        decision["uncovered"] = json!(line);
    }
    // Fields of the project file this build does not know, said once a session starts.
    if !ignored.is_empty()
        && event.lifecycle == "session-start"
        && crate::hook::shows_notice(event.host, event.lifecycle)
    {
        let line = craft_engine::contracts::ignored_line(&ignored);
        decision["notice"] = json!(match decision["notice"].as_str() {
            Some(earlier) => format!("{earlier}\n{line}"),
            None => line,
        });
    }
    // Tracker identities a prompt names, kept for the service setup proposal; never its text.
    if let Some(prompt) = event.prompt.filter(|_| event.lifecycle == "before-prompt")
        && crate::service_setup::remember(event.root, &settings, prompt).is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // Who can answer, as the environment the host started this hook with declares it.
    if let (Some(session), lifecycle @ ("session-start" | "before-prompt")) =
        (event.session.filter(|s| !s.is_empty()), event.lifecycle)
        && crate::ticket::note_attendance(
            event.root,
            session,
            event.host,
            lifecycle == "session-start",
        )
        .is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // A prompt after an intake may answer its questions: a repeated intake is reassessed.
    if let (Some(session), "before-prompt") =
        (event.session.filter(|s| !s.is_empty()), event.lifecycle)
        && crate::ticket::heard(event.root, session, true).is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // A prompt that starts work from a ticket, once per ticket in a session.
    if let (Some(prompt), true) = (
        event.prompt.filter(|_| event.lifecycle == "before-prompt"),
        event.context_supported && craft_engine::ticket::enabled(&settings),
    ) && let Some(reference) = craft_engine::ticket::reference(prompt)
    {
        let session = event.session.filter(|s| !s.is_empty());
        let known = session.and_then(|session| crate::ticket::recorded(event.root, session));
        if known.as_deref() == Some(reference.as_str()) {
            // Taken in already in this session.
        } else if !craft_engine::ticket::delivers_change(delivery::requested_intent(prompt)) {
            // A story, plan, charter, review or question about the ticket reads it and
            // changes no code: no delivery choice, and nothing recorded, so a later request
            // to change it still gets one.
            decision["ticket"] = json!({"reference": reference,
                "read": crate::ticket::read_with(&settings, &reference).unwrap_or_default()});
        } else {
            // With the tracker's read, Craft takes the labels, state, criteria and named
            // files from it and Git; the agent states only what they cannot show.
            let read =
                crate::ticket::read_step(&settings, &reference).filter(|_| session.is_some());
            let stated = if read.is_some() {
                "--issue-data <file> --questions <n> [--path <file>]... [--affects schema|config|state|hooks|api]..."
            } else {
                "--criteria clear|unclear|missing --questions <n> [--label <name>]... [--path <file>]... [--affects schema|config|state|hooks|api]..."
            };
            let mut command = format!(
                "{} ticket --ticket {reference} {stated} --host {}",
                crate::craft(),
                event.host
            );
            if let Some(session) = session {
                command.push_str(&format!(" --session {session}"));
            }
            decision["ticket"] = json!({"reference": reference, "command": command,
                                        "read": read.unwrap_or_default()});
            // The ticket's intake is the session's delivery choice: no work offer follows it.
            if let Some(session) = session
                && crate::ticket::work_offer_due(event.root, session, || true, || true, false)
                    .is_err()
            {
                recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            }
        }
    } else if let (Some(session), true) = (
        event.session.filter(|s| !s.is_empty()),
        event.context_supported && craft_engine::ticket::enabled(&settings),
    ) && delivery::session_records(&settings)
        && let Some(offer) = work_offer(event, &settings, session, recorder, hook)
    {
        // Work no ticket names is offered the same delivery choice: only where the session
        // keeps the record that says it was offered.
        decision["work"] = offer;
    }
    // A decision the user states is cued to be recorded, with or without a bound task.
    if let (Some(prompt), Some(session), true) = (
        event.prompt.filter(|_| event.lifecycle == "before-prompt"),
        event.session.filter(|s| !s.is_empty()),
        event.context_supported,
    ) && craft_engine::delivery::states_decision(prompt)
    {
        decision["decisionCue"] = json!({"command": format!(
            "{} task-decide --session {session} --by user --decision \"<the decision>\" [--why \"<reason>\"] [--rejected \"<alternative>\"]",
            crate::craft()
        )});
    }
    // Files the session's plan task changed outside the ones it declares, said again only
    // when they change.
    if let (Some(session), true) = (
        event.session.filter(|s| !s.is_empty()),
        event.lifecycle == "before-prompt" && event.context_supported,
    ) {
        match plan_drift(event.root, session) {
            Ok(Some(found)) => decision["planDrift"] = found,
            Ok(None) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
    }
    account(event, &settings, &mut decision, recorder, hook);
    Ok(decision)
}

const DRIFT_BYTES: usize = 1024;

/// The drift of the session's plan task when the files it names differ from those last shown;
/// the record keeps which were shown, so an unchanged set is not repeated every turn.
fn plan_drift(root: &Path, session: &str) -> Result<Option<Value>, Failure> {
    let Some(found) = crate::plan::drift(root, session)? else {
        return Ok(None);
    };
    let named = found["files"]
        .as_array()
        .is_some_and(|files| !files.is_empty());
    let shown = named.then(|| craft_engine::hash(found.to_string().as_bytes()));
    let file = craft_platform::state::file(root, "drift.json", true, Some(session))?;
    let saved = crate::session::read_record(&file, DRIFT_BYTES).unwrap_or(Value::Null);
    if saved["shown"] == json!(shown) {
        return Ok(None);
    }
    craft_platform::state::write(
        &file,
        &json!({"formatVersion": 1, "shown": shown}),
        DRIFT_BYTES,
        false,
    )?;
    Ok(named.then_some(found))
}

/// The offer of a delivery choice for work no ticket names, when this event is its start:
/// once per piece of work, and once more when work Craft decided as direct grows into another
/// module.
fn work_offer(
    event: &Event,
    settings: &Value,
    session: &str,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Option<Value> {
    let written = written_files(event);
    let mut failed = false;
    let mut kept = |result: Result<bool, Failure>| {
        result.unwrap_or_else(|_| {
            failed = true;
            false
        })
    };
    let mut why = None;
    let mut due = false;
    if event.lifecycle == "before-tool" && event.edit_context && starts_branch(event) {
        let again = kept(crate::ticket::pickup::branched(event.root, session));
        if again {
            why = Some("this branch starts other work than the session decided on".to_owned());
        }
        due = kept(crate::ticket::work_offer_due(
            event.root,
            session,
            || true,
            || task_bound(event.root, session),
            again,
        ));
    } else if starts_work(event, &written) {
        due = kept(crate::ticket::work_offer_due(
            event.root,
            session,
            || changes(event, session, &written),
            || task_bound(event.root, session),
            false,
        ));
    }
    if !due && event.edit_context && !written.is_empty() {
        match crate::ticket::pickup::outgrown(event.root, settings, session, &written) {
            Ok(added) if !added.is_empty() => {
                why = Some(format!(
                    "this work was decided as direct and now also changes {}",
                    added.join(", ")
                ));
                due = true;
            }
            Ok(_) => {}
            Err(_) => failed = true,
        }
    }
    if failed {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    due.then(|| {
        json!({"why": why, "command": format!(
            "{} ticket --work <name> --criteria clear|unclear|missing --questions <n> --path <file> [--path <file>]... --host {} --session {session}",
            crate::craft(),
            event.host
        )})
    })
}

fn task_bound(root: &Path, session: &str) -> bool {
    crate::session::active_task(root, Some(session)).map_or(true, |task| task.is_some())
}

/// The pull request this event opens for the project's repository, where the project offers
/// it a review and the session keeps the record of the answer.
fn opened_pull(event: &Event, settings: &Value) -> Option<crate::ticket::review::Pull> {
    use craft_engine::ticket::pull;
    if !pull::enabled(settings) || !delivery::session_records(settings) {
        return None;
    }
    let mut directory = event.cwd.to_path_buf();
    let opened = match event.command.filter(|command| !command.is_empty()) {
        Some(command) => {
            let opened = pull::opened(command)?;
            let env = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
            let wanted = |word: &str, _: &[&str]| {
                matches!(
                    word,
                    "pr" | "mr" | "api" | "repos" | "rest" | "devops" | "push"
                )
            };
            let call = ["git", "gh", "glab", "az"]
                .iter()
                .flat_map(|program| standards::directories(command, &env, program, &wanted))
                .last();
            if let Some(standards::CommitDirectory::Changes(changes)) =
                call.map(|call| call.directory)
            {
                directory.extend(changes);
            }
            opened
        }
        None => {
            let input = &event.tool_call["input"];
            let opened = pull::tool_opened(event.tool_call["tool"].as_str()?, input)?;
            if pull::tool_repository(input)
                .is_some_and(|name| !crate::ticket::review::has_remote(&directory, name))
            {
                return None;
            }
            opened
        }
    };
    let moves = event
        .command
        .is_some_and(|command| project_commit(event, command));
    project_directory(event.root, &directory)
        .then(|| crate::ticket::review::pull(&directory, &opened, moves))
        .flatten()
}

/// Whether this event's command creates a branch, or a worktree for one, in the project's
/// repository.
fn starts_branch(event: &Event) -> bool {
    event.command.is_some_and(|command| {
        project_git(event, command, &craft_engine::ticket::pickup::starts_work)
            .next()
            .is_some()
    })
}

/// The project files this event's edit or shell command names as written, from its root.
fn written_files(event: &Event) -> Vec<String> {
    let named: Vec<String> = match (event.edit, event.command) {
        (true, _) if event.files.is_empty() => {
            event.file.iter().map(|file| (*file).to_owned()).collect()
        }
        (true, _) => event.files.iter().map(|file| (*file).to_owned()).collect(),
        (false, Some(command)) if event.lifecycle == "before-tool" => {
            shell_written(event.cwd, command)
        }
        _ => Vec::new(),
    };
    named
        .iter()
        .filter_map(|file| project_file(event.root, event.cwd, Some(file)))
        .filter(|file| !file.is_empty())
        .collect()
}

/// Whether a tool call about to run changes the project's repository: an edit, a commit, or a
/// shell command that names a file it writes there. A command that reads an issue may save
/// what it read, and a document may be about an issue rather than its work.
fn changes_project(event: &Event, session: &str, reads: bool) -> bool {
    if event
        .command
        .is_some_and(|command| project_commit(event, command))
    {
        return true;
    }
    let written = written_files(event);
    if reads
        || !written.is_empty()
            && written
                .iter()
                .all(|f| craft_engine::ticket::pickup::document(f))
    {
        return false;
    }
    (event.edit && repository_edit(event) || !written.is_empty())
        && changes(event, session, &written)
}

/// Files a program the shell ran wrote without naming them, seen in the working tree.
fn wrote_unseen(event: &Event) -> bool {
    worktree::uncommitted(event.root).is_ok_and(|files| {
        let now = std::time::SystemTime::now();
        // Craft's own records change with every call.
        files
            .iter()
            .filter(|f| !f.starts_with(".craft/"))
            .any(|file| {
                event
                    .root
                    .join(file)
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .is_ok_and(|at| now.duration_since(at).map_or(true, |age| age < UNSEEN))
            })
    })
}

/// How recently a file was written to be the work of the command that just ended.
const UNSEEN: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether this event starts work on a change: a prompt that asks for one, or an edit the
/// host delivers context for.
fn starts_work(event: &Event, written: &[String]) -> bool {
    match event.lifecycle {
        "before-prompt" => event
            .prompt
            .and_then(delivery::requested_intent)
            .is_some_and(|intent| intent == "implement"),
        "before-tool" => event.edit_context && (event.edit || !written.is_empty()),
        // The tree is read only while the offer is due, see [`changes`].
        "after-tool" => {
            event.context_supported
                && event
                    .command
                    .is_some_and(craft_engine::ticket::pickup::writes_unseen)
        }
        _ => false,
    }
}

/// Whether work that starts here is a change of the repository: a prompt asking for one, or
/// an edit while no request established an intent that writes no code (a story, plan,
/// charter, review or lookup writes its document) of a file Git does not ignore or exclude.
fn changes(event: &Event, session: &str, written: &[String]) -> bool {
    if event.lifecycle == "before-prompt" {
        return true;
    }
    let intent = intent_file(event.root, session, false)
        .and_then(|file| read_intent(&file))
        .unwrap_or(Value::Null);
    if !craft_engine::ticket::delivers_change(intent["intent"].as_str()) {
        return false;
    }
    if event.lifecycle == "after-tool" {
        return wrote_unseen(event);
    }
    if event.edit && event.files.is_empty() && event.file.is_none() {
        return true;
    }
    // A file outside the project, such as one in a sibling worktree, counts as a change.
    let outside = event.edit && written.len() < event.files.len().max(1);
    outside
        || written
            .iter()
            .any(|path| !worktree::ignored(event.root, path).unwrap_or(false))
}

/// The answer budget of the session's context window: Project Intelligence answers stay
/// within it and an identical one is not repeated. Without session records there is no
/// record to hold a budget, and each answer is bounded on its own as before.
struct Answers<'a> {
    root: &'a Path,
    session: Option<&'a str>,
    record: Option<Value>,
    /// Why an answer was held back at this event.
    held: Option<delivered::Answer>,
}

impl Answers<'_> {
    /// The session's record, read once; unreadable reads as none, so answers go out.
    fn record(&mut self) -> &Value {
        let (root, session) = (self.root, self.session);
        self.record.get_or_insert_with(|| {
            session
                .and_then(|session| crate::hook::delivered::read(root, session).ok())
                .unwrap_or(Value::Null)
        })
    }

    /// Whether the window has no room left, so the lookup need not run.
    fn spent(&mut self) -> bool {
        let spent = self.session.is_some() && delivered::window_spent(self.record());
        if spent {
            self.held = Some(delivered::Answer::OverBudget);
        }
        spent
    }

    fn admit(&mut self, answer: Value) -> Option<Value> {
        if self.session.is_none() {
            return Some(answer);
        }
        let key = delivered::answer_key(&answer);
        match delivered::answer(self.record(), &key, answer.to_string().len()) {
            delivered::Answer::Deliver => Some(answer),
            held => {
                self.held = Some(held);
                None
            }
        }
    }
}

/// Record what the hook delivers in the session's delivery record, and at the end of a turn
/// give the user the session summary where the host shows one. `decision.delivered` carries
/// the counts the hook's telemetry event reports.
fn account(
    event: &Event,
    settings: &Value,
    decision: &mut Value,
    recorder: &mut Recorder,
    hook: &Operation,
) {
    use crate::hook::{
        ANSWER, CHECKPOINT, KEPT_RULES, RESUME, ROUTING, SCOPE_STANDARDS, SESSION_DECISIONS,
        STANDARDS, TESTS,
    };
    let shaped = crate::hook::shaped(decision, event.host, event.lifecycle);
    let mut take = |field: &str| {
        decision
            .as_object_mut()
            .and_then(|fields| fields.shift_remove(field))
            .unwrap_or(Value::Null)
    };
    let held = match take("held").as_str() {
        Some("repeated") => Some(delivered::Answer::Repeated),
        Some(_) => Some(delivered::Answer::OverBudget),
        None => None,
    };
    let checks = take("checked");
    let changed = take("changed");
    let search = take("search");
    let restored = take("restore");
    let kept = |name: &str| shaped.kept.contains(&name);
    let context = &decision["context"];
    let answered = match context["kind"].as_str() {
        Some("answer") if kept(ANSWER) => Some(&context["data"]),
        Some("routing") if kept(ROUTING) => context["data"].get("answer").filter(|a| !a.is_null()),
        _ => None,
    }
    .map(|answer| (delivered::answer_key(answer), answer.to_string().len()));
    // A search's answer the host's ceiling left out did not reach the model either.
    let search = search.is_object().then(|| {
        let reason = |value: &Value, known: &[&'static str]| {
            value
                .as_str()
                .and_then(|reason| known.iter().copied().find(|k| *k == reason))
        };
        let skips: Vec<&'static str> = delivered::SEARCH_SKIPS.iter().map(|(r, _)| *r).collect();
        let skipped = reason(&search["skipped"], &skips);
        delivered::Searched {
            call: event.call,
            skipped: skipped.or((answered.is_none()).then_some("context-taken")),
            withheld: reason(&search["withheld"], answer::WITHHELD),
        }
    });
    // Findings the ceiling left out were not raised with the model.
    let checked: Vec<Checked> = if decision.get("standards").is_none() || kept(STANDARDS) {
        checks
            .as_array()
            .into_iter()
            .flatten()
            .map(|check| Checked {
                scope: check["scope"].as_str().unwrap_or_default().to_string(),
                kinds: check["kinds"].as_str().unwrap_or_default().to_string(),
                keys: check["keys"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|key| key.as_str().map(str::to_owned))
                    .collect(),
                rules: check["rules"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|named| {
                        Some((named[0].as_str()?.to_owned(), named[1].as_str()?.to_owned()))
                    })
                    .collect(),
                edited: check["edited"] == true,
            })
            .collect()
    } else {
        Vec::new()
    };
    // A hint that gave the model all of its scope's standards, whole, spares a resume them.
    let mut sections = shaped.sections.clone();
    if kept(ROUTING)
        && let Some(given) = context["data"]["standards"].as_array()
        && crate::hook::resume_keeps_context(event.host)
        && let Some(session) = event.session.filter(|s| !s.is_empty())
    {
        let (record, task) = session_scope(event.root, session, recorder, hook);
        let files = record["files"].as_array().cloned().unwrap_or_default();
        let pinned = standards::pinned(settings, record["intent"].as_str(), &files, task.as_ref());
        let whole = !shaped.truncated
            && pinned.iter().all(|standard| {
                given.iter().any(|shown| {
                    shown["id"] == standard["id"] && shown["checklist"] == standard["checklist"]
                })
            });
        if let Some((name, key)) = crate::hook::scope_section(&pinned) {
            // Shown in part, a changed text is neither the one held before nor the new one.
            let held = || {
                crate::hook::delivered::read(event.root, session)
                    .ok()
                    .and_then(|record| {
                        Some(delivered::held_sections(&record)?.get(name)? == key.as_str())
                    })
            };
            if whole {
                sections.push((name, Some(key)));
            } else if held() == Some(false) {
                sections.push((name, None));
            }
        }
    }
    let delivery = Delivery {
        context_bytes: shaped.bytes(),
        dropped: shaped.dropped.len(),
        answer: answered.as_ref().map(|(key, bytes)| (key.as_str(), *bytes)),
        notice: search.is_some_and(|_| decision["context"]["data"].get("indexing").is_some()),
        search,
        held,
        checked: &checked,
        empty_test: kept(TESTS),
        // A restoration is context given back after the host dropped it. A session the host
        // starts again keeps its transcript, so what a start restates is not counted; a
        // headless run starts the session at every turn.
        resume: (kept(RESUME) || kept(CHECKPOINT))
            && !matches!(event.lifecycle, "before-compact" | "session-start"),
        sections: &sections,
    };
    decision["delivered"] = json!({
        "contextBytes": delivery.context_bytes, "droppedPieces": delivery.dropped,
        "heldAnswers": u64::from(held.is_some()),
    });
    // A resume the host's output ceiling left out did not reach the model: it stays pending
    // for the next event that can show it.
    let restated = [
        RESUME,
        CHECKPOINT,
        KEPT_RULES,
        SCOPE_STANDARDS,
        SESSION_DECISIONS,
    ];
    let restored = match restored.as_str() {
        Some("delivered") if shaped.dropped.iter().any(|name| restated.contains(name)) => {
            let left = event
                .session
                .filter(|s| !s.is_empty())
                .map(|session| update_restore(event.root, session, restore::dropped));
            if matches!(left, Some(Err(_))) {
                recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            }
            Some("dropped")
        }
        Some(state @ ("prepared" | "nothing" | "delivered")) => Some(state),
        _ => None,
    };
    if let Some(restored) = restored {
        decision["delivered"]["restore"] = json!(restored);
    }
    let Some(session) = event
        .session
        .filter(|s| !s.is_empty() && delivery::session_records(settings))
    else {
        return;
    };
    let root = event.root;
    // Where the host takes no context at this tool call, the model is given it at its next call.
    if crate::hook::holds_for_next_call(event.host, event.lifecycle)
        && !shaped.context.is_empty()
        && crate::hook::next_call::hold(root, session, &shaped.context).is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    let compacted = matches!(event.lifecycle, "before-compact" | "after-compact");
    let eventful = delivery.context_bytes > 0
        || delivery.dropped > 0
        || delivery.held.is_some()
        || delivery.search.is_some()
        || !delivery.checked.is_empty();
    // A quiet hook touches no record; a compaction only one that holds an answer window.
    let pending = eventful
        || (compacted
            && crate::hook::delivered::read(root, session)
                .is_ok_and(|record| delivered::new_window(&record).is_some()));
    if pending
        && crate::hook::delivered::update(root, session, |record| {
            let window = compacted.then(|| delivered::new_window(record)).flatten();
            delivered::recorded(window.as_ref().unwrap_or(record), &delivery).or(window)
        })
        .is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // The repository's ledger keeps what the session counted, whether or not the host shows
    // the user a line.
    if event.lifecycle == "turn-end" && crate::ledger::record(root, session, now_ms()).is_err() {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // One line for the user once the turn ends, never beside a held stop: what Craft did in
    // the session and, when Craft holds a fact that calls for one, the next step.
    let notice = event.lifecycle == "turn-end"
        && shaped.stop.is_none()
        && crate::hook::shows_notice(event.host, event.lifecycle);
    if !notice {
        return;
    }
    let summarize = delivery::session_summary(settings);
    let changed: Vec<String> = changed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file.as_str().map(str::to_owned))
        .collect();
    let next = crate::hook::delivery::next_step::line(
        root, settings, event.host, session, &changed, recorder, hook,
    );
    let due = crate::hook::delivered::read(root, session)
        .is_ok_and(|record| delivered::notice_due(&record, summarize, next.as_deref()).is_some());
    if due {
        let mut line = None;
        let shown = crate::hook::delivered::update(root, session, |record| {
            let (text, updated) = delivered::notice_due(record, summarize, next.as_deref())?;
            line = text;
            Some(updated)
        });
        match shown {
            Ok(Some(_)) => {
                if let Some(line) = line {
                    decision["notice"] = json!(line);
                }
            }
            Ok(None) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
    }
}

fn decide(
    event: &Event,
    settings: &Value,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Result<Value, Failure> {
    let root = event.root;
    if event.lifecycle == "agent-start" {
        return Ok(delegation(root, settings, event, recorder, hook));
    }
    let session = event.session.filter(|s| !s.is_empty());
    // A test command the host just ran: its verdict, kept with the tree it ran on.
    let observed = match (
        event.test_run.filter(|_| delivery::test_runs(settings)),
        session,
    ) {
        (Some(verdict), Some(session)) => observe_run(root, session, event, verdict)
            .map_err(|_| recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook))
            .ok(),
        _ => None,
    };
    if let (Some(session), Some(prompt), "before-prompt") = (session, event.prompt, event.lifecycle)
        && delivery::test_runs(settings)
        && crate::test_runs::arrived(root, session, prompt).is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    if event.lifecycle == "after-tool-failure" {
        return Ok(json!({"decision": "allow"}));
    }
    let task = active_task(root, session).unwrap_or_else(|_| {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        None
    });
    let source = if task.is_some() {
        "session-binding"
    } else {
        "unavailable"
    };
    let task_identity = json!({"session": event.session, "task": task, "source": source});
    let housekeeping = match event.lifecycle {
        "session-start" => Some(Action::Maintain),
        "before-prompt" if task.is_some() => Some(Action::Touch),
        _ => None,
    };
    if let Some(action) = housekeeping {
        let request = scratch::Request {
            root,
            session,
            task: task.as_deref(),
            action,
            input: &json!({}),
            settings,
        };
        // Optional housekeeping never prevents delivery.
        if scratch::run(request, recorder, hook).is_err() {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
    }
    if event.lifecycle == "session-start" {
        warm_evidence(root);
        if let Some(session) = session
            && crate::hook::stop_review::baseline(root, session, settings).is_err()
        {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
    }
    let prompt = (event.lifecycle == "before-prompt").then(|| event.prompt.unwrap_or(""));
    // Every project file the edit writes: one, or each file of a patch.
    let mut edited: Vec<String> = Vec::new();
    if event.edit {
        let named = event.file.into_iter().chain(event.files.iter().copied());
        for path in named.filter_map(|f| project_file(root, event.cwd, Some(f))) {
            if !path.is_empty() && !edited.contains(&path) {
                edited.push(path);
            }
        }
    }
    // A shell command that names the project files it writes is an edit of them: their first
    // write gets the edit's routing hint and, once written, its standards check.
    if !event.edit
        && matches!(event.lifecycle, "before-tool" | "after-tool")
        && let Some(command) = event.command
    {
        for path in shell_written(event.cwd, command)
            .iter()
            .filter_map(|f| project_file(root, event.cwd, Some(f)))
        {
            if !path.is_empty() && !edited.contains(&path) {
                edited.push(path);
            }
        }
    }
    let edit = event.edit || !edited.is_empty();
    // An edit outside the project has no project route; it is not a delivery failure. A
    // patch is routed when any file it writes is the project's, not only its first.
    let file = match edited.first() {
        Some(first) => Some(first.clone()),
        None => project_file(root, event.cwd, event.file),
    };
    // Without session records an existing record is still read, never created or changed.
    let records = delivery::session_records(settings);
    let intent_file = match session {
        Some(session) if prompt.is_some() || edit || event.lifecycle == "turn-end" => {
            Some(intent_file(root, session, records)?)
        }
        _ => None,
    };
    let record = intent_file.as_deref().map_or(Value::Null, |file| {
        read_intent(file).unwrap_or_else(|_| {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            Value::Null
        })
    });
    // The session's first change of the repository while no task is bound starts its
    // implicit task: decisions recorded so far and later belong to that work.
    if let (Some(session), true, true) = (session, records, event.lifecycle == "after-tool")
        && !edited.is_empty()
        && craft_engine::ticket::delivers_change(record["intent"].as_str())
        && implicit_task(root, session, &edited, event.edit).is_err()
    {
        recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
    }
    // What the record says a reopened session still holds. Without a record, after a compaction
    // or on a host not known to keep its context, everything is given again.
    let reopened = session
        .filter(|_| event.resumed && records && crate::hook::resume_keeps_context(event.host))
        .and_then(|session| crate::hook::delivered::read(root, session).ok())
        .filter(Value::is_object);
    let held_sections = reopened
        .as_ref()
        .and_then(|record| delivered::held_sections(record).cloned());
    let facts = delivery::Facts {
        session: session.is_some(),
        context_supported: event.context_supported,
        edit: edit && event.edit_context,
        established: record["intent"].as_str(),
        file_routed: !edited.is_empty()
            && edited
                .iter()
                .all(|file| delivery::file_routed(&record, file)),
        prompt,
        started: event.lifecycle == "session-start",
        context_changing: event.lifecycle == "before-compact",
        context_restored: event.lifecycle == "after-compact",
        context_kept: reopened.is_some(),
        turn_finished: event.lifecycle == "turn-end",
        // Marked only when there is something to restate: a bound task's records, kept rules
        // or the scope's standards. Prompts and tool results carry it.
        restore_pending: (prompt.is_some() || event.lifecycle == "after-tool")
            && session.is_some_and(|session| restore_pending(root, session)),
    };
    let pending = facts.restore_pending;
    let plan = delivery::plan(&facts, settings);
    if let (true, Some(session)) = (plan.invalidate_hint, session) {
        invalidate_hint(root, session, event.host, recorder, hook);
    }
    let services = if plan.services {
        Some(crate::integration::prepared(
            settings, None, None, recorder, hook,
        )?)
    } else {
        None
    };
    // Hook answers, on prompts and on searches, follow the managed-lookup switch.
    let answers = settings["efficiency"]["lookup"]["enabled"] == true;
    let mut budget = Answers {
        root,
        session: session.filter(|_| records),
        record: None,
        held: None,
    };
    let routing = match (plan.intent, file.as_deref()) {
        (Some(intent), Some(file)) => {
            let files: Vec<Value> = if edit {
                edited.iter().map(|f| json!(f)).collect()
            } else if file.is_empty() {
                vec![]
            } else {
                vec![json!(file)]
            };
            // What the host installed beside this hook's package; unknown outside a bundle.
            let packages = event.package.and_then(|package| {
                let bundle = std::env::var_os(crate::PACKAGE_ROOT)?;
                let bundle = std::fs::canonicalize(bundle).ok()?;
                craft_platform::host_install::packages(event.host, root, &bundle, package)
            });
            let risks: Vec<String> = plan.risks.iter().map(|risk| risk.to_string()).collect();
            let request = routing::Request {
                packages: packages.as_deref(),
                intent: Some(intent),
                files: &files,
                risks: &risks,
                host: event.host,
                delegate: false,
                task: None,
                verification_mode: None,
                artifact: plan.artifact,
            };
            let steps = plan.steps;
            let mut plan = crate::guidance::route(settings, &request, recorder, hook)?;
            plan["taskIdentity"] = task_identity;
            // A prompt that names a skill chose its guidance; no step of another competes.
            if !steps && let Some(plan) = plan.as_object_mut() {
                plan.remove("steps");
            }
            if plan.get("steps").is_some() || plan.get("references").is_some() {
                crate::guidance::locate_guidance(&mut plan, &crate::guidance::hook_package_roots());
            }
            // This hook's own executable is the runtime the lookup runs.
            let runtime = std::env::current_exe().ok();
            let runtime = runtime.as_deref().and_then(Path::to_str);
            if let Some(lookup) = delivery::lookup(intent, runtime, &root.to_string_lossy()) {
                plan["lookup"] = lookup;
                // A ready lookup explains itself: naming its skill sent models to read the
                // skill, then the package instructions and setup, before one command.
                if let Some(plan) = plan.as_object_mut() {
                    plan.remove("skills");
                    plan.remove("next");
                }
            }
            // An edit is already the work: its hint keeps the scope's standards and
            // references, not the step that starts the work.
            if edit && let Some(plan) = plan.as_object_mut() {
                plan.remove("next");
                // Work that writes documents named its skills at the prompt; its edit adds
                // the standards of the files written.
                if intent != "implement" {
                    plan.remove("skills");
                }
            }
            // A verified answer serves any route: a question about decision records reads as
            // planning, one about a configuration key may route nowhere else.
            if let Some(answer) = prompt
                .filter(|_| answers)
                .and_then(|p| prompt_answer(root, p, &mut budget, recorder, hook))
            {
                plan["answer"] = answer;
            }
            // The route still establishes the session's intent below.
            Some(plan).filter(|plan| delivery::speaks(plan, prompt.is_some()))
        }
        // A prompt no intent claims still gets the answer to the lookup it asks, alone.
        (None, Some(_)) if event.context_supported => prompt
            .filter(|_| answers)
            .and_then(|p| prompt_answer(root, p, &mut budget, recorder, hook))
            .map(|answer| json!({"answer": answer})),
        _ => None,
    };
    // A request establishes its intent; an edit only once it is routed.
    let routed_edit = edit && routing.is_some();
    if let (Some(intent), Some(target)) = (plan.establish, intent_file.as_deref())
        && records
        && (prompt.is_some() || routed_edit)
    {
        let now = now_ms() as u64;
        if write_intent(target, |record| {
            if !routed_edit || edited.is_empty() {
                return delivery::established(record, intent, None, now);
            }
            // Each written file joins the record; unchanged when all were there.
            let mut next: Option<Value> = None;
            for file in &edited {
                let current = next.as_ref().unwrap_or(record);
                if let Some(updated) = delivery::established(current, intent, Some(file), now) {
                    next = Some(updated);
                }
            }
            next
        })
        .is_err()
        {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
    }
    // A file written while the session plans is its planning evidence, by content hash.
    if let (true, "after-tool", Some(target)) = (
        records && edit && record["intent"] == "plan",
        event.lifecycle,
        intent_file.as_deref(),
    ) {
        for path in &edited {
            let recorded = content_hash(&root.join(path)).and_then(|hash| match hash {
                Some(hash) => write_intent(target, |record| {
                    delivery::planning_recorded(record, path, &hash)
                }),
                None => Ok(()),
            });
            if recorded.is_err() {
                recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            }
        }
    }
    // The checkpoint, the turn's review and its change record describe the same tree: nothing
    // this hook does changes it.
    let tree = Reading::of(root);
    let mut saved = None;
    if let (true, Some(session)) = (plan.save_checkpoint, session) {
        // Only state and explicit metadata: never prompts, transcripts or tool output.
        let metadata = task.as_ref().map_or(json!({}), |t| json!({"taskId": t}));
        // A checkpoint that cannot be saved, such as one over its size in a worktree with many
        // uncommitted files, is reported as unavailable; the turn's review and the ledger
        // still run.
        let checkpoint = checkpoint::save_from(&tree, session, &metadata, None, recorder, hook);
        // Whatever tool wrote it (an edit, a shell redirect, a script), a file the turn
        // changed after the plan was requested is the session's planning evidence.
        if let (Ok(checkpoint), true, Some(target), Some(since)) = (
            checkpoint,
            records && event.lifecycle == "turn-end" && record["intent"] == "plan",
            intent_file.as_deref(),
            record["since"].as_u64(),
        ) && planning_written(root, target, &checkpoint["state"]["status"], since).is_err()
        {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
        }
    }
    // A bound task's records come back with its checkpoint; kept rules and the scope's
    // standards come back whether or not checkpoints are enabled. The record says the resume
    // was prepared, or that the compaction left nothing to restate.
    let mut restored = None;
    if let (true, Some(session)) = (records && event.lifecycle == "before-compact", session) {
        let restate = (plan.mark_restore && task.is_some())
            || restatable(root, settings, session, recorder, hook);
        // With checkpoints off, a compaction with nothing to restate writes no new state; an
        // earlier record is still updated, so it does not speak for this compaction.
        let record = restate
            || plan.mark_restore
            || restore_record(root, session).is_ok_and(|record| !record.is_null());
        let at = now_ms();
        if record {
            match update_restore(root, session, |record| {
                restore::compacted(record, event.host, at, restate)
            }) {
                Ok(()) => restored = Some(if restate { "prepared" } else { "nothing" }),
                Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
            }
        }
    }
    if let Some(session) = session {
        if plan.recover_checkpoint {
            saved = Some(checkpoint::recover(root, session, recorder, hook)?);
            // Delivered here, so the next prompt does not repeat it.
            if event.context_supported && restore_pending(root, session) {
                restored = Some(restore_delivered(root, session, event, recorder, hook));
            }
        } else if plan.read_checkpoint {
            saved = Some(json!({"saved": checkpoint::read(root, session, recorder, hook)?}));
        }
    }
    let mut decision = delivery::decision(
        routing.as_ref(),
        saved.as_ref(),
        services.as_ref(),
        event.lifecycle == "before-compact",
    );
    // A project that declares no standards of its own hears once which ones its files support.
    if event.lifecycle == "session-start"
        && delivery::convention_proposals(settings)
        && (event.context_supported || crate::hook::shows_notice(event.host, event.lifecycle))
    {
        match crate::conventions::offer(root, settings) {
            Ok(Some(offer)) => {
                decision["notice"] = json!(craft_engine::conventions::offer_line(&offer));
                decision["conventions"] = offer;
            }
            Ok(None) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
    }
    // A project with no code host or tasks binding hears once which setup this machine's facts
    // support.
    if event.lifecycle == "session-start"
        && (event.context_supported || crate::hook::shows_notice(event.host, event.lifecycle))
    {
        match crate::service_setup::offer(root, settings) {
            Ok(Some(offer)) => {
                let line = offer["line"].as_str().unwrap_or_default().to_owned();
                decision["notice"] = json!(match decision["notice"].as_str() {
                    Some(earlier) => format!("{earlier}\n{line}"),
                    None => line,
                });
                decision["serviceSetup"] = offer;
            }
            Ok(None) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
    }
    // This package's runtime is not the one it was built with: said, never a reason to stop
    // answering, which would also drop the safety policy.
    if event.lifecycle == "session-start"
        && (event.context_supported || crate::hook::shows_notice(event.host, event.lifecycle))
        && let Some(found) = crate::altered_runtime::found()
    {
        let package = event.package.unwrap_or("this package");
        let line = craft_engine::doctor::altered_runtime_line(package, &found);
        decision["notice"] = json!(match decision["notice"].as_str() {
            Some(earlier) => format!("{line}\n{earlier}"),
            None => line.clone(),
        });
        decision["alteredRuntime"] = json!(line);
    }
    // Earlier sessions the host ran here without Craft's hooks, said once, when they run again.
    if event.lifecycle == "session-start"
        && (event.context_supported || crate::hook::shows_notice(event.host, event.lifecycle))
    {
        let installed = std::env::var_os(crate::PACKAGE_ROOT)
            .and_then(|bundle| craft_platform::host_install::installed_ms(Path::new(&bundle)));
        let safety = craft_engine::safety::enabled(settings);
        if let Some(found) = crate::hook_gap::found(root, event.host, session, installed, safety) {
            let line = craft_engine::hook_gap::line(&found);
            decision["notice"] = json!(match decision["notice"].as_str() {
                Some(earlier) => format!("{earlier}\n{line}"),
                None => line,
            });
            decision["hookGap"] = found;
        }
    }
    // The stable launcher of Craft's Claude status line, once setup wrote one, follows an
    // update that removed the package it ran: at a session start, and at a prompt of a
    // session the update moved to the new package. Best effort: the status line is optional.
    if matches!(event.lifecycle, "session-start" | "before-prompt")
        && event.host == "claude"
        && !cfg!(windows)
        && let (Some(package), Some(launcher)) = (event.package, crate::package_launcher())
        && let Some(file) = craft_platform::host_launcher::status_line(package)
    {
        let _ = craft_platform::host_launcher::repoint_if_gone(&file, &launcher);
    }
    // A reopened session whose tree is as its checkpoint left it learns nothing from it: what
    // the start would say without one is compared instead.
    let data = &decision["context"]["data"];
    if held_sections.is_some()
        && decision["context"]["kind"] == "checkpoint"
        && data["changed"] == false
        && data["changeDetection"]["complete"] == true
    {
        match &services {
            Some(services) => {
                decision["context"] = json!({"kind": "services", "data": services["services"]});
            }
            None => {
                decision
                    .as_object_mut()
                    .expect("decision object")
                    .remove("context");
            }
        }
    }
    // A resumed session restates the checked and reviewed standards of its scope: rules a
    // compaction dropped from context come back with the work they govern, whether or not
    // a task was bound to it.
    let resuming = match decision["context"]["kind"].as_str() {
        Some("resume") => true,
        Some("checkpoint") => plan.recover_checkpoint,
        _ => false,
    };
    if let (true, Some(session)) = (resuming, session) {
        let (record, task) = session_scope(root, session, recorder, hook);
        let files = record["files"].as_array().cloned().unwrap_or_default();
        let pinned = standards::pinned(settings, record["intent"].as_str(), &files, task.as_ref());
        if !pinned.is_empty() {
            // On their own they are left out where the session still holds them.
            if held_sections.is_some() && decision["context"]["kind"] == "checkpoint" {
                decision["scopeStandards"] = json!(pinned);
            } else {
                decision["context"]["data"]["standards"] = json!(pinned);
            }
        }
        // Whether the tests the session ran still speak for the tree it resumes on.
        let repositories = crate::session::active_binding(root, session)
            .ok()
            .flatten()
            .and_then(|binding| binding.get("repositories").cloned());
        let status = if delivery::test_runs(settings) {
            crate::test_runs::status(&tree, session, repositories.as_ref())
        } else {
            Ok(None)
        };
        match status {
            Ok(Some(tests)) => decision["context"]["data"]["tests"] = tests,
            Ok(None) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
    }
    // Whenever the context is rebuilt (a session starts, resumes, compacts or clears, or the
    // next event after a compaction the host does not report), the rules the user kept come
    // back, and the scope's standards when no task record or checkpoint restated them.
    let rebuilt = event.context_supported
        && (matches!(event.lifecycle, "session-start" | "after-compact")
            || plan.recover_checkpoint
            || pending);
    if let (true, Some(session)) = (rebuilt, session) {
        match crate::kept_rules::shown(root) {
            Ok(rules) if !rules.is_empty() => decision["keptRules"] = json!(rules),
            Ok(_) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
        // A bound task's resume carries its decisions; the session's own come back beside it.
        match session_decisions(root, session) {
            Ok(view) if !view.is_null() => decision["sessionDecisions"] = view,
            Ok(_) => {}
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
        // Without checkpoints nothing else clears the marker: delivered here, once.
        if pending && !plan.recover_checkpoint {
            restored = Some(restore_delivered(root, session, event, recorder, hook));
        }
        if !resuming {
            // A cleared session starts with no scope of its own: the one it replaced lends
            // its standards once, never its task.
            let cleared = event
                .cleared
                .then(|| cleared_scope(root, session, event.host))
                .and_then(|found| {
                    found
                        .map_err(|_| {
                            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook)
                        })
                        .ok()
                        .flatten()
                });
            let (record, task) =
                cleared.unwrap_or_else(|| session_scope(root, session, recorder, hook));
            let files = record["files"].as_array().cloned().unwrap_or_default();
            let pinned =
                standards::pinned(settings, record["intent"].as_str(), &files, task.as_ref());
            if !pinned.is_empty() {
                decision["scopeStandards"] = json!(pinned);
            }
        }
    }
    // A search the model just ran gets its verified answer in the same tool result: no turn.
    // Each search is counted with what became of it; the count adds nothing to the context.
    let searching = event.lifecycle == "after-tool" && event.context_supported && answers;
    let looked = match searching
        .then(|| answer::search_in(event.pattern, event.command, event.powershell))
    {
        None | Some(answer::Search::None) => None,
        Some(answer::Search::Skipped(reason)) => Some(Looked::skipped(reason)),
        Some(search) => match search_scope(event) {
            None => Some(Looked::skipped("other-checkout")),
            Some(_) if decision.get("context").is_some() => Some(Looked::skipped("context-taken")),
            Some(paths) => {
                let names = match search {
                    answer::Search::Name(value) => vec![(value, false)],
                    answer::Search::Declaration(value) => vec![(value, true)],
                    answer::Search::Names(names) => names,
                    answer::Search::None | answer::Search::Skipped(_) => Vec::new(),
                };
                Some(search_answer(
                    root,
                    &names,
                    &paths,
                    &mut budget,
                    recorder,
                    hook,
                ))
            }
        },
    };
    if let Some(looked) = looked {
        if let Some(answer) = looked.answer {
            decision["context"] = json!({"kind": "answer", "data": answer});
        }
        decision["search"] = json!({
            "skipped": looked.skipped, "withheld": looked.withheld, "notice": looked.notice,
        });
    }
    match budget.held {
        Some(delivered::Answer::Repeated) => decision["held"] = json!("repeated"),
        Some(_) => decision["held"] = json!("over-budget"),
        None => {}
    }
    if let Some(held) = held_sections {
        decision["heldSections"] = Value::Object(held);
    }
    // The session identity a started or restored session needs for task commands.
    if let (true, Some(session)) = (plan.identify_session, session) {
        let mut identity = json!({"id": session, "task": task});
        if plan.offer_handoff && task.is_none() {
            match crate::handoff::offer(root, session) {
                Ok(offered) if !offered.is_empty() => identity["handoff"] = json!(offered),
                Ok(_) => {}
                Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
            }
        }
        if plan.offer_handoff && task.is_none() {
            match earlier_planning(root, session) {
                Ok(found) if !found.is_empty() => identity["planning"] = json!(found),
                Ok(_) => {}
                Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
            }
        }
        if plan.offer_handoff {
            // Plans whose work is done are closed first; one that fails to close stays listed.
            if crate::plan::settle(root).is_err() {
                recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            }
            match crate::plan::listing(root, session) {
                Ok(plans) if !plans.is_empty() => identity["plans"] = json!(plans),
                Ok(_) => {}
                Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
            }
        }
        if crate::package_launcher().is_some() {
            identity["craft"] = json!(crate::craft());
        }
        decision["session"] = identity;
    }
    // A run that exited cleanly but ran no test verifies nothing; the model hears it at once.
    if let Some(run) = observed.filter(|run| {
        event.context_supported
            && matches!(run["reason"].as_str(), Some("zero-tests" | "all-skipped"))
    }) {
        decision["tests"] = run;
    }
    // A file or commit just written in a declared standard's scope gets its anchor check in
    // the same tool result. Findings are reported, never enforced; passing checks stay quiet.
    if event.lifecycle == "after-tool" && event.context_supported {
        let (found, checked) = standard_findings(root, settings, event, &edited);
        if !found.is_empty() {
            decision["standards"] = json!(found);
        }
        if !checked.is_empty() {
            decision["checked"] = checks(&checked);
        }
    }
    // A turn that changed files ends with one summary of what is new, where the host can
    // hold the stop and continue with it.
    if let (true, Some(session)) = (
        event.lifecycle == "turn-end" && crate::hook::continues_turn(event.host),
        session,
    ) {
        let intent = record["intent"].as_str();
        let attribute = crate::hook::attributes_writes(event.host);
        let stopped = crate::hook::stop_review::stop(
            &tree,
            session,
            settings,
            intent,
            event.stop_active,
            attribute,
            event.host,
        );
        match stopped {
            Ok(stopped) => {
                if let Some(summary) = stopped.summary {
                    decision["stop"] = summary;
                }
                if !stopped.checked.is_empty() {
                    decision["checked"] = checks(&stopped.checked);
                }
                if !stopped.changed.is_empty() {
                    decision["changed"] = json!(stopped.changed);
                }
                if stopped.deferred {
                    decision["stopDeferred"] = json!(true);
                }
            }
            Err(_) => recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook),
        }
    }
    let eligible = decision["context"]["kind"] == "routing"
        && settings["routing"]["dedupeHints"] == true
        && event.context_supported
        && decision.get("context").is_some();
    if let (true, Some(session)) = (eligible, session)
        && let Err(message) = reuse_hint(
            root,
            session,
            event.host,
            settings,
            &mut decision,
            recorder,
            hook,
        )
    {
        recorder.report("cache", "CACHE_UNAVAILABLE", Map::new(), hook);
        decision["warning"] = json!(format!("Routing hint reuse unavailable: {message}"));
    }
    // What became of a compaction's resume at this event, for the record of what was shown.
    if let Some(restored) = restored {
        decision["restore"] = json!(restored);
    }
    Ok(decision)
}

/// The decision when the host starts a worker of its own: the standards of the delegating
/// session's scope as the worker's context. The host passes no delegated prompt, so the scope
/// is what the session established and its bound plan task owns. Nothing to carry stays quiet.
fn delegation(
    root: &Path,
    settings: &Value,
    event: &Event,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Value {
    let mut decision = json!({"decision": "allow"});
    let Some(session) = event.session.filter(|s| {
        !s.is_empty() && event.context_supported && standards::worker_standards(settings)
    }) else {
        return decision;
    };
    let (record, task) = session_scope(root, session, recorder, hook);
    let files = record["files"].as_array().cloned().unwrap_or_default();
    let intent = record["intent"].as_str();
    let found = standards::delegated(settings, intent, &files, task.as_ref());
    if !found.is_empty() {
        decision["delegation"] = json!({"intent": intent, "standards": found});
    }
    decision
}

/// Whether a session without a bound task has anything to restate after a compaction: rules
/// the user kept or check and review standards of its scope.
/// The decisions the session holds that no bound task does, one line each, with its implicit
/// task: all of them while no task is bound, and any a task could not take over or recorded
/// while its binding was for another checkout. Null when there are none.
fn session_decisions(root: &Path, session: &str) -> Result<Value, Failure> {
    let record = crate::session::read_decisions(root, session)?;
    Ok(craft_engine::session::resume::unbound_view(&record))
}

fn restatable(
    root: &Path,
    settings: &Value,
    session: &str,
    recorder: &mut Recorder,
    hook: &Operation,
) -> bool {
    if crate::kept_rules::shown(root).is_ok_and(|rules| !rules.is_empty())
        || session_decisions(root, session).is_ok_and(|view| !view.is_null())
    {
        return true;
    }
    let (record, task) = session_scope(root, session, recorder, hook);
    let files = record["files"].as_array().cloned().unwrap_or_default();
    !standards::pinned(settings, record["intent"].as_str(), &files, task.as_ref()).is_empty()
}

/// The scope of the session a clear replaced: of the other sessions `host` ran in this
/// worktree, the one whose records changed last, read from its directory as
/// [`session_scope`] reads a session's own. `None` when there is none.
fn cleared_scope(
    root: &Path,
    session: &str,
    host: &str,
) -> Result<Option<(Value, Option<Value>)>, Failure> {
    let own = state::location(root, Some(session))?.session_id;
    let latest = |directory: &state::sweep::Directory| {
        directory
            .entries
            .iter()
            .map(|e| e.modified)
            .max()
            .unwrap_or(0)
    };
    let mut found: Option<(i64, state::sweep::Directory)> = None;
    for directory in state::sweep::sessions(root, craft_engine::session::handoff::SCANNED)? {
        if directory.id == own || !directory.complete {
            continue;
        }
        let manifest = read_record(&directory.path.join(state::MANIFEST), state::MANIFEST_BYTES)
            .unwrap_or(Value::Null);
        if manifest["host"] != host {
            continue;
        }
        let at = latest(&directory);
        if found.as_ref().is_none_or(|(newest, _)| at > *newest) {
            found = Some((at, directory));
        }
    }
    let Some((_, directory)) = found else {
        return Ok(None);
    };
    let record = read_intent(&directory.path.join("intent.json")).unwrap_or(Value::Null);
    let binding = read_record(
        &directory.path.join("task.json"),
        crate::session::BINDING_BYTES,
    )?;
    let task = binding["task"].as_str().map(|id| {
        let mut files = Vec::new();
        for entry in directory
            .entries
            .iter()
            .filter(|e| e.file && e.name.starts_with("activity-") && e.name.ends_with(".json"))
        {
            let state = read_record(
                &directory.path.join(&entry.name),
                crate::session::STATE_BYTES,
            )
            .unwrap_or(Value::Null);
            if state["taskRecord"]["id"] == id {
                files = state["taskRecord"]["files"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
        }
        planned_scope(root, &binding, files)
    });
    Ok(Some((record, task)))
}

/// What a session established (its intent record) and the scope of the task bound to it.
/// Unreadable state reads as nothing established and is reported.
fn session_scope(
    root: &Path,
    session: &str,
    recorder: &mut Recorder,
    hook: &Operation,
) -> (Value, Option<Value>) {
    let record = intent_file(root, session, false)
        .and_then(|file| read_intent(&file))
        .unwrap_or_else(|_| {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            Value::Null
        });
    let task = match crate::session::active_binding(root, session) {
        Ok(binding) => binding.map(|binding| bound_task(root, session, &binding, recorder, hook)),
        Err(_) => {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            None
        }
    };
    (record, task)
}

/// Record a test run the session's host just ran, over the bound task's repositories.
fn observe_run(
    root: &Path,
    session: &str,
    event: &Event,
    verdict: &Value,
) -> Result<Value, Failure> {
    let repositories = crate::session::active_binding(root, session)?
        .and_then(|binding| binding.get("repositories").cloned());
    let ran = crate::test_runs::Ran {
        host: event.host,
        command: event.command.unwrap_or_default(),
        call: event.call,
    };
    // Moved to the background: it has not run yet, and its result arrives with a later prompt.
    if let Some(background) = verdict.get("background") {
        crate::test_runs::started(root, session, &ran, background, repositories.as_ref())?;
        return Ok(Value::Null);
    }
    crate::test_runs::record(root, session, &ran, verdict, repositories.as_ref())
}

/// The scope of the task bound to a session: the files its task record names and, for a
/// plan task, the plan's owned paths, in the shape [`standards::for_task`] reads.
fn bound_task(
    root: &Path,
    session: &str,
    binding: &Value,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Value {
    let files: Vec<Value> = binding["task"]
        .as_str()
        .and_then(|task| crate::session::read_state(root, session, task, recorder, hook).ok())
        .and_then(|state| state["taskRecord"]["files"].as_array().cloned())
        .unwrap_or_default();
    planned_scope(root, binding, files)
}

/// A bound task's scope: `files` its record names and, for a plan task, the plan's owned
/// paths and files.
fn planned_scope(root: &Path, binding: &Value, mut files: Vec<Value>) -> Value {
    let planned = binding["plan"]
        .as_str()
        .and_then(|plan| crate::plan::read(root, plan).ok().flatten())
        .and_then(|saved| {
            saved["tasks"]
                .as_array()?
                .iter()
                .find(|task| task["id"] == binding["task"])
                .cloned()
        });
    let scope = planned
        .as_ref()
        .map_or(Value::Null, |task| task["scope"].clone());
    for file in planned
        .iter()
        .flat_map(|task| task["files"].as_array().cloned().unwrap_or_default())
    {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    json!({"files": files, "scope": scope})
}

/// How large a written file an anchor check reads; larger files are left unchecked.
const STANDARD_BYTES: u64 = 512 * 1024;
/// How recent `HEAD` must be to be the commit the shell command just made.
const COMMIT_FRESH_SECONDS: u64 = 120;

/// The scopes a check covered, as the decision carries them to the delivery record.
fn checks(checked: &[Checked]) -> Value {
    json!(
        checked
            .iter()
            .map(|c| {
                json!({"scope": c.scope, "kinds": c.kinds, "keys": c.keys, "rules": c.rules,
                    "edited": c.edited})
            })
            .collect::<Vec<_>>()
    )
}

/// Add the findings in failing `verdicts`, for one kind of check, to `scope`.
fn add_found(scope: &mut Checked, kind: char, verdicts: &[Value]) {
    for verdict in verdicts {
        for finding in verdict["findings"].as_array().into_iter().flatten() {
            scope.found(
                kind,
                &verdict["standard"],
                &finding["rule"],
                &finding["message"],
            );
        }
    }
}

/// Anchor check results for the files an edit wrote or the commit a shell command made, and
/// the scopes those checks covered, found or clean.
fn standard_findings(
    root: &Path,
    settings: &Value,
    event: &Event,
    edited: &[String],
) -> (Vec<Value>, Vec<Checked>) {
    // A patch or a shell command writes several files: each finding then names its file.
    let several = edited.len() > 1;
    let (mut found, mut checked) = (Vec::new(), Vec::new());
    // Findings the session was told for a file and has not fixed are not said again.
    let told = match event
        .session
        .filter(|s| !s.is_empty() && !edited.is_empty())
    {
        Some(session) => crate::hook::delivered::read(root, session).unwrap_or(Value::Null),
        None => Value::Null,
    };
    for file in edited {
        let (verdicts, scope) = file_findings(root, settings, file, &told);
        checked.extend(scope.map(|scope| Checked {
            edited: true,
            ..scope
        }));
        found.extend(verdicts.into_iter().map(|mut verdict| {
            if several {
                verdict["file"] = json!(file);
            }
            verdict
        }));
    }
    let checks = standards::commit_checks(settings);
    if event.edit
        || checks.is_empty()
        || !event
            .command
            .is_some_and(|command| project_commit(event, command))
    {
        return (found, checked);
    }
    // A failed commit leaves an older HEAD; only a commit made just now is the one written.
    // At a workspace root that is the newest one among its member repositories.
    let now = now_ms() as u64 / 1000;
    let written = crate::project::checkouts(root)
        .iter()
        .filter_map(|checkout| {
            let output = craft_platform::process::git(
                &checkout.directory,
                &["log", "-1", "--format=%ct%n%B"],
                64 * 1024,
            )
            .ok()??;
            let output = String::from_utf8_lossy(&output);
            let (time, message) = output.split_once('\n').unwrap_or((&output, ""));
            let time = time.trim().parse::<u64>().ok()?;
            (now.saturating_sub(time) <= COMMIT_FRESH_SECONDS)
                .then(|| (time, message.trim_end().to_owned()))
        })
        .max_by_key(|(time, _)| *time);
    let Some((_, message)) = written else {
        return (found, checked);
    };
    let verdicts = standards::verdicts(&checks, &message, None);
    let mut commit = Checked {
        scope: "commit".into(),
        kinds: "c".into(),
        ..Checked::default()
    };
    add_found(&mut commit, 'c', &verdicts);
    checked.push(commit);
    found.extend(verdicts);
    (found, checked)
}

/// Mark the session's implicit task at its first change of the repository: the first of
/// `edited` that Git neither ignores nor excludes, written by an edit tool or a shell command.
/// Nothing when a task is bound or the implicit task already started.
fn implicit_task(root: &Path, session: &str, edited: &[String], edit: bool) -> Result<(), Failure> {
    // Read without asking Git about the checkout: any binding of the session counts.
    if crate::session::read_decisions(root, session)?
        .get("implicit")
        .is_some_and(|i| !i.is_null())
        || crate::session::bound(root, session)?
    {
        return Ok(());
    }
    let Some(file) = edited
        .iter()
        // A file Git could not answer for starts nothing: the first change is recorded once.
        .find(|path| worktree::ignored(root, path).is_ok_and(|ignored| !ignored))
    else {
        return Ok(());
    };
    let at = craft_engine::timestamp::format(crate::telemetry::now_ms());
    let via = if edit { "edit" } else { "shell" };
    crate::session::update_decisions(root, session, |record| {
        craft_engine::session::resume::implicit(record, file, via, &at)?;
        Ok(())
    })
}

/// The files a shell command names as written, resolved against `cwd` only where a copy or
/// move lands in an existing directory: each source then lands inside it by its own name.
fn shell_written(cwd: &Path, command: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for written in delivery::writes::shell_writes(command) {
        if written.sources.is_empty() || !cwd.join(&written.path).is_dir() {
            paths.push(written.path);
            continue;
        }
        for source in &written.sources {
            let name = Path::new(source).file_name().and_then(|n| n.to_str());
            if let Some(name) = name {
                let directory = written.path.trim_end_matches(['/', '\\']);
                paths.push(format!("{directory}/{name}"));
            }
        }
    }
    paths
}

/// Anchor, declared rule and module dependency check results for one written project file
/// the session was not `told` of yet, and the scope they covered with every finding; none for
/// a file no check reads. A rule reads the file against `HEAD`, as `craft check` would now.
pub(crate) fn file_findings(
    root: &Path,
    settings: &Value,
    file: &str,
    told: &Value,
) -> (Vec<Value>, Option<Checked>) {
    let checks = standards::file_checks(settings, file);
    let imports = !standards::import_checks(settings, file).is_empty();
    let held = crate::checks::rules::applying(settings, file);
    if checks.is_empty() && !imports && held.is_empty() {
        return (Vec::new(), None);
    }
    let path = root.join(file);
    let bytes = match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() <= STANDARD_BYTES => std::fs::read(&path),
        _ => return (Vec::new(), None),
    };
    let Ok(bytes) = bytes else {
        return (Vec::new(), None);
    };
    let mut found = if checks.is_empty() {
        Vec::new()
    } else {
        standards::verdicts(&checks, &String::from_utf8_lossy(&bytes), Some(file))
    };
    let mut scope = Checked {
        scope: file.to_string(),
        ..Checked::default()
    };
    add_found(&mut scope, 'a', &found);
    if !checks.is_empty() {
        scope.kinds.push('a');
    }
    let depends = crate::dependencies::verdicts(root, settings, file, &bytes);
    if imports {
        scope.kinds.push('d');
        add_found(&mut scope, 'd', &depends);
    }
    found = delivered::unheard(told, file, 'a', found);
    found.extend(delivered::unheard(told, file, 'd', depends));
    // Git unreadable now: the rules wait for the next write or the stop, never guess lines.
    if !held.is_empty()
        && let Ok(base) = crate::checks::rules::Base::of_file(root, file)
    {
        let rules = if base.changed(file) {
            let added = base.added(file);
            crate::checks::rules::file_verdicts(&held, file, &bytes, added.as_deref())
        } else {
            Vec::new()
        };
        scope.kinds.push('r');
        add_found(&mut scope, 'r', &rules);
        found.extend(delivered::unheard(told, file, 'r', rules));
    }
    if scope.kinds.is_empty() {
        return (found, None);
    }
    (found, Some(scope))
}

/// Start indexing the project in the background, so the session's first lookup finds a warm
/// index. Only for a Git worktree with evidence enabled, unless `CRAFT_EVIDENCE_WARM=0` (for
/// short-lived checkouts); where the platform cannot detach a process, the first lookup
/// indexes within its own budget as before.
fn warm_evidence(root: &Path) {
    if std::env::var_os("CRAFT_EVIDENCE_WARM").is_some_and(|value| value == "0") {
        return;
    }
    let enabled = crate::project::configuration(root)
        .ok()
        .and_then(|config| craft_engine::contracts::evidence_enabled(&config).ok())
        .unwrap_or(false);
    if !enabled || !root.ancestors().any(|dir| dir.join(".git").exists()) {
        return;
    }
    // Only the `craft` executable starts itself; a library caller such as a test harness
    // would start a copy of itself with arguments it does not understand.
    let program = std::env::current_exe()
        .ok()
        .filter(|exe| exe.file_stem().is_some_and(|stem| stem == "craft"));
    if let (Some(program), Some(root_arg)) = (program, root.to_str()) {
        let args = ["project-evidence", "warm", "--enable", "--root", root_arg];
        let _ = craft_platform::process::spawn_detached(&program, &args, root);
    }
}

/// Where a hook lookup reads and how long it may refresh the index: the root-relative places
/// a search reads, none for the whole project, whether the search asks for the declaration of
/// its name, and the refresh budget in milliseconds.
#[derive(Clone, Copy)]
struct Scope<'a> {
    paths: &'a [String],
    declaration: bool,
    refresh_ms: u64,
}

/// Index refresh all prompt-time lookups of one prompt may spend together; the prompt waits
/// for it, and sources it defers are searched literally.
const PROMPT_REFRESH_MS: u64 = 1_000;

/// Index refresh a search answer may spend: enough for the few sources an edit changed
/// since the index was warmed; a larger refresh leaves the search unanswered.
const SEARCH_REFRESH_MS: u64 = 200;

/// The cited answer to the structural lookup a prompt asks, or `None` when it asks none or
/// the answer is not certain. The lookup is recorded as a discovery under the hook; one that
/// cannot run leaves the prompt with its runnable lookup alone.
fn prompt_answer(
    root: &Path,
    prompt: &str,
    budget: &mut Answers,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Option<Value> {
    let (ask, value) = answer::question(prompt)?;
    if budget.spent() {
        return None;
    }
    let answer = evidence_answer(
        root,
        (ask, &value),
        Scope {
            paths: &[],
            declaration: false,
            refresh_ms: PROMPT_REFRESH_MS,
        },
        &mut crate::question::Lookups::default(),
        recorder,
        hook,
        |result, declarations, _| answer::answered(ask, &value, result, declarations),
    )
    .ok()?;
    budget.admit(answer)
}

/// What became of the lookup a search the model ran asked for: the answer to deliver, or why
/// there is none.
#[derive(Default)]
struct Looked {
    answer: Option<Value>,
    skipped: Option<&'static str>,
    withheld: Option<answer::Withheld>,
    /// The answer is the note that the index is not ready.
    notice: bool,
}

impl Looked {
    fn skipped(reason: &'static str) -> Self {
        Looked {
            skipped: Some(reason),
            ..Looked::default()
        }
    }
}

/// The verified answer for each name a search the model just ran looks for (marked `true` when
/// it asks for the declaration): its declaration and callers, or the one declaration of a
/// name nothing calls; or, for one name, a note that the index is not built yet when that is
/// why it has no answer. The answers of several names come together, as many as fit. The
/// model keeps its own search result either way.
fn search_answer(
    root: &Path,
    names: &[(String, bool)],
    paths: &[String],
    budget: &mut Answers,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Looked {
    if budget.spent() {
        return Looked::skipped("answer-budget");
    }
    // Every name and place this search asks about, over one check of the project's sources.
    let mut lookups = crate::question::Lookups::default();
    let mut waiting = None;
    let mut found = Vec::new();
    let mut unanswered = Vec::new();
    let mut failed = false;
    for (value, declaration) in names {
        // The places the search reads first; when they give no answer, the whole project, as
        // a search of a place that misses the name (a file that does not declare it, a doc)
        // still learns where the index holds it.
        let attempts: &[&[String]] = if paths.is_empty() {
            &[&[]]
        } else {
            &[paths, &[]]
        };
        let mut looked = Err(None);
        for paths in attempts {
            let scope = Scope {
                paths,
                declaration: *declaration,
                refresh_ms: SEARCH_REFRESH_MS,
            };
            looked = evidence_answer(
                root,
                ("callers", value),
                scope,
                &mut lookups,
                recorder,
                hook,
                |result, declarations, scoped| {
                    let found =
                        answer::usages_within(value, *declaration, result, declarations, scoped);
                    found.or_else(|withheld| {
                        waiting = waiting.or(answer::waiting(result));
                        // One note that the index is not ready stands for the whole search.
                        match names.len() {
                            1 => answer::indexing(result).ok_or(withheld),
                            _ => Err(withheld),
                        }
                    })
                },
            );
            // Only a lookup that ran and withheld its answer is worth another scope.
            if !matches!(looked, Err(Some(_))) {
                break;
            }
        }
        match looked {
            Ok(answer) => found.push(answer),
            Err(Some(withheld)) => unanswered.push((value.clone(), withheld)),
            Err(None) => failed = true,
        }
    }
    let looked = match (names.len(), found.len()) {
        (1, 1) => Ok(found.remove(0)),
        (_, 0) if unanswered.is_empty() && failed => Err(None),
        (_, 0) => Err(unanswered.first().map(|(_, withheld)| *withheld)),
        _ => answer::several(found, &unanswered).map_err(Some),
    };
    match looked {
        Err(None) => Looked::skipped("failed"),
        Err(Some(withheld)) => Looked {
            withheld: Some(withheld),
            ..Looked::skipped("withheld")
        },
        // A note held back as a repeat still says why the search has no answer.
        Ok(found) => match budget.admit(found) {
            Some(found) => Looked {
                answer: Some(found),
                skipped: waiting,
                notice: waiting.is_some(),
                ..Looked::default()
            },
            None => Looked::skipped(waiting.unwrap_or(match budget.held {
                Some(delivered::Answer::Repeated) => "repeated",
                _ => "answer-budget",
            })),
        },
    }
}

/// Ask Project Intelligence `ask` about `value` within the scope's one refresh budget, then the
/// declaration when callers can answer at all, and certify the pair with `certify`. An answer
/// it withholds is recorded with its reason and delivers nothing: `Err` carries that reason,
/// or `None` when the lookup could not run.
fn evidence_answer(
    root: &Path,
    (ask, value): (&str, &str),
    scope: Scope,
    lookups: &mut crate::question::Lookups,
    recorder: &mut Recorder,
    hook: &Operation,
    certify: impl FnOnce(&Value, Option<&Value>, Option<&Value>) -> Result<Value, answer::Withheld>,
) -> Result<Value, Option<answer::Withheld>> {
    let operation = recorder.start("discovery.completed", Some(hook));
    let started = std::time::Instant::now();
    let mut lookup = |ask: &str, paths: &[String], recorder: &mut Recorder| {
        let input = json!({"ask": ask, "value": value, "paths": paths, "limit": answer::rows(ask)});
        let spent = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        // A later lookup queries the index the first one just refreshed, so it needs no
        // budget of its own; one millisecond keeps the refresh bounded rather than unlimited.
        let refresh = scope.refresh_ms.saturating_sub(spent).max(1);
        // Only indexed rows are delivered, so a literal search of the whole scope would be
        // spent for nothing.
        let literal = crate::question::Literal::Gaps;
        crate::question::answer(root, &input, refresh, lookups, literal, |request| {
            let context = crate::discovery::Context {
                root,
                session: None,
                task: None,
                preferences: None,
                observed: &json!({}),
            };
            crate::discovery::run(request, context, recorder, &operation)
        })
        .ok()
    };
    let result = lookup(ask, scope.paths, recorder);
    // A cold or partial index cannot answer callers, so the declaration lookup would only
    // add latency to an event that gets no answer.
    let declarations = match (ask, &result) {
        // A complete callers lookup: its declarations answer with it, or alone for a name
        // nothing calls or a search for the declaration of a name with many callers. A name
        // is declared once or not in the whole project, wherever the search reads.
        ("callers", Some(result)) if answer::declarations_help(result) => {
            lookup("declaration", &[], recorder)
        }
        _ => None,
    };
    // A search for a declaration of a name declared more than once in the project, within
    // narrower places: the declarations there.
    let scoped = match &declarations {
        Some(declarations)
            if scope.declaration
                && !scope.paths.is_empty()
                && !answer::declared_once(declarations) =>
        {
            lookup("declaration", scope.paths, recorder)
        }
        _ => None,
    };
    let certified = result
        .as_ref()
        .map(|result| certify(result, declarations.as_ref(), scoped.as_ref()));
    let withheld = certified.as_ref().and_then(|c| c.as_ref().err().copied());
    let answered = certified.and_then(Result::ok);
    let rows = answered
        .as_ref()
        .and_then(|a| a["rows"].as_array())
        .map_or(0, Vec::len);
    let indexing = answered
        .as_ref()
        .is_some_and(|a| a.get("indexing").is_some());
    let mut attributes = Map::from_iter([
        ("evidenceCount".to_string(), json!(rows)),
        (
            "complete".to_string(),
            json!(answered.is_some() && !indexing),
        ),
        (
            "reason".to_string(),
            json!(match (&result, &answered) {
                (None, _) => "unavailable",
                (_, None) => "incomplete",
                // The index has not built what this lookup needs yet.
                _ if indexing => "deferred",
                _ => "observed",
            }),
        ),
    ]);
    if let Some(withheld) = withheld {
        attributes.insert("withheld".to_string(), json!(withheld));
    }
    recorder.complete(operation, attributes, None);
    answered.ok_or(withheld)
}

fn hint_file(root: &Path, session: &str, host: &str) -> Result<PathBuf, Failure> {
    let name = format!("routing-{}.json", &identity(&[host, session])[..24]);
    Ok(state::file(root, &name, true, Some(session))?)
}

/// Whether context changed and the bound task has not been resumed since. Unreadable reads
/// as not pending: a missed resume costs what it did before, a repeated one costs bytes.
fn restore_pending(root: &Path, session: &str) -> bool {
    state::file(root, "restore.json", false, Some(session))
        .ok()
        .and_then(|file| read_record(&file, restore::BYTES).ok())
        .is_some_and(|record| restore::pending(&record))
}

/// The session's restore record; `Null` when there is none.
pub(crate) fn restore_record(root: &Path, session: &str) -> Result<Value, Failure> {
    let file = state::file(root, "restore.json", false, Some(session))?;
    read_record(&file, restore::BYTES)
}

/// Write the session's restore record after `change`; one that cannot be read is replaced,
/// as it reads as no pending resume.
fn update_restore(
    root: &Path,
    session: &str,
    change: impl FnOnce(&Value) -> Value,
) -> Result<(), Failure> {
    let record = restore_record(root, session).unwrap_or(Value::Null);
    let file = state::file(root, "restore.json", true, Some(session))?;
    Ok(state::write(
        &file,
        &change(&record),
        restore::BYTES,
        false,
    )?)
}

/// Mark the pending resume delivered at this event; `"delivered"`, or `"unavailable"` when
/// the record could not be written.
fn restore_delivered(
    root: &Path,
    session: &str,
    event: &Event,
    recorder: &mut Recorder,
    hook: &Operation,
) -> &'static str {
    let name = restore::event_name(event.host, event.lifecycle)
        .unwrap_or_else(|| event.lifecycle.to_owned());
    let at = now_ms();
    match update_restore(root, session, |record| {
        restore::delivered(record, event.lifecycle, &name, at)
    }) {
        Ok(()) => "delivered",
        Err(_) => {
            recorder.report("state", "STATE_UNAVAILABLE", Map::new(), hook);
            "unavailable"
        }
    }
}

fn intent_file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    Ok(state::file(root, "intent.json", create, Some(session))?)
}

/// Bytes hashed for planning evidence; a larger file is not recorded.
const ARTIFACT_BYTES: u64 = 2 * 1024 * 1024;

/// The content hash of a regular file, `None` when it is absent or too large.
fn content_hash(file: &Path) -> Result<Option<String>, Failure> {
    match std::fs::symlink_metadata(file) {
        Ok(meta) if meta.is_file() && meta.len() <= ARTIFACT_BYTES => {
            let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
            Ok(Some(hash(&bytes)))
        }
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string().into()),
    }
}

/// Record as planning evidence each file in a snapshot `status` modified at or after `since`
/// (Unix milliseconds). Paths are relative to the repository root, so a project below it
/// finds none.
fn planning_written(root: &Path, target: &Path, status: &Value, since: u64) -> Result<(), Failure> {
    let mut written = Vec::new();
    for path in delivery::written_paths(status.as_array().map_or(&[], Vec::as_slice)) {
        let file = root.join(&path);
        let modified = std::fs::symlink_metadata(&file)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_millis());
        if modified.is_some_and(|ms| ms >= u128::from(since))
            && let Some(hash) = content_hash(&file)?
        {
            written.push((path, hash));
        }
    }
    if written.is_empty() {
        return Ok(());
    }
    write_intent(target, |record| {
        let mut next: Option<Value> = None;
        for (path, hash) in &written {
            if let Some(updated) =
                delivery::planning_recorded(next.as_ref().unwrap_or(record), path, hash)
            {
                next = Some(updated);
            }
        }
        next
    })
}

/// This session's planning evidence, each artifact with whether its file still has the
/// recorded content.
pub fn planning(root: &Path, session: &str) -> Result<Vec<Value>, Failure> {
    let record = read_intent(&intent_file(root, session, false)?)?;
    planning_of(root, &record)
}

fn planning_of(root: &Path, record: &Value) -> Result<Vec<Value>, Failure> {
    let entries = record["planning"].as_array().cloned().unwrap_or_default();
    entries
        .into_iter()
        .map(|mut entry| {
            let path = entry["path"].as_str().unwrap_or_default();
            let current = content_hash(&root.join(path))?;
            entry["current"] = json!(current.as_deref() == entry["contentHash"].as_str());
            Ok(entry)
        })
        .collect()
}

/// Planning evidence of earlier sessions in this worktree whose files still have the recorded
/// content, newest first: what a new session may continue from. No tasks are implied.
pub fn earlier_planning(root: &Path, session: &str) -> Result<Vec<Value>, Failure> {
    let own = state::location(root, Some(session))?.session_id;
    let mut found: Vec<(i64, Value)> = Vec::new();
    for directory in state::sweep::sessions(root, craft_engine::session::handoff::SCANNED)? {
        let Some(entry) = directory
            .entries
            .iter()
            .find(|e| e.file && e.name == "intent.json")
        else {
            continue;
        };
        if directory.id == own {
            continue;
        }
        let Ok(record) = read_intent(&directory.path.join("intent.json")) else {
            continue;
        };
        for mut artifact in planning_of(root, &record)? {
            if artifact["current"] == true {
                artifact.as_object_mut().expect("entry").remove("current");
                artifact["from"] = json!(directory.id);
                found.push((entry.modified, artifact));
            }
        }
    }
    found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    Ok(found
        .into_iter()
        .take(delivery::PLANNING_ARTIFACTS)
        .map(|(_, artifact)| artifact)
        .collect())
}

fn read_intent(file: &Path) -> Result<Value, Failure> {
    let record = read_record(file, INTENT_BYTES).map_err(|f| f.message)?;
    delivery::validate_intent(&record)?;
    Ok(record)
}

/// Apply `update` to the current record under its lock; a busy record keeps its state.
fn write_intent(file: &Path, update: impl FnOnce(&Value) -> Option<Value>) -> Result<(), Failure> {
    let Some(_lock) = state::lock(file)? else {
        return Ok(());
    };
    match update(&read_intent(file)?) {
        Some(next) => Ok(state::write(file, &next, INTENT_BYTES, false)?),
        None => Ok(()),
    }
}

fn generation_file(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".generation");
    PathBuf::from(name)
}

fn read_hint(file: &Path) -> Result<Value, Failure> {
    let hint = read_record(file, HINT_BYTES).map_err(|f| f.message)?;
    delivery::validate_hint(&hint)?;
    Ok(hint)
}

/// A new generation key, independent of the hint lock, so an invalidation during an
/// in-flight delivery still takes effect.
fn invalidate_hint(
    root: &Path,
    session: &str,
    host: &str,
    recorder: &mut Recorder,
    hook: &Operation,
) {
    let operation = recorder.start("cache.invalidated", Some(hook));
    let result = (|| -> Result<(), Failure> {
        let file = generation_file(&hint_file(root, session, host)?);
        read_hint(&file)?;
        let key = hash(uuid()?.as_bytes());
        let generation = json!({"formatVersion": 1, "key": key, "emittedAt": now_ms()});
        Ok(state::write(&file, &generation, HINT_BYTES, false)?)
    })();
    recorder.complete(
        operation,
        Map::new(),
        result.is_err().then_some("CACHE_UNAVAILABLE"),
    );
    if result.is_err() {
        recorder.report("cache", "CACHE_UNAVAILABLE", Map::new(), hook);
    }
}

/// Suppress a routing hint identical to one emitted within the reuse window; otherwise
/// record the hint the host is about to receive.
fn reuse_hint(
    root: &Path,
    session: &str,
    host: &str,
    settings: &Value,
    decision: &mut Value,
    recorder: &mut Recorder,
    hook: &Operation,
) -> Result<(), Failure> {
    let file = hint_file(root, session, host)?;
    let Some(_lock) = state::lock(&file)? else {
        recorder.report("cache", "STATE_BUSY", Map::new(), hook);
        return Ok(());
    };
    let previous = read_hint(&file)?;
    let generation = read_hint(&generation_file(&file))?;
    // A step the session holds is not sent again; a hint left with nothing new stays unsent.
    let before = decision["context"].clone();
    let steps = delivery::unsent_steps(
        &previous,
        generation["key"].as_str(),
        &mut decision["context"],
    );
    if decision["context"] != before
        && !delivery::informative(&delivery::shown(&decision["context"]))
    {
        decision
            .as_object_mut()
            .expect("decision object")
            .remove("context");
        return Ok(());
    }
    let key = delivery::hint_key(generation["key"].as_str(), settings, &decision["context"]);
    let now = now_ms();
    let fresh_step = decision["context"]["data"]["steps"].is_array();
    let reused = !fresh_step && delivery::hint_valid(&previous, &key, now as f64);
    let (hits, misses) = if reused { (1, 0) } else { (0, 1) };
    let attributes = Map::from_iter([
        ("reused".to_string(), json!(reused)),
        ("cacheHits".to_string(), json!(hits)),
        ("cacheMisses".to_string(), json!(misses)),
    ]);
    recorder.observe("cache.observed", attributes, hook, &[]);
    if reused {
        decision
            .as_object_mut()
            .expect("decision object")
            .remove("context");
        return Ok(());
    }
    // Eligible hints are delivered: the host supports context and the decision carries it.
    let mut hint = json!({"formatVersion": 1, "key": key, "emittedAt": now});
    if !steps.is_empty() {
        hint["steps"] = json!(steps);
        hint["generation"] = generation["key"].clone();
    }
    let named = delivery::named_references(&previous, generation["key"].as_str());
    if !named.is_empty() {
        hint["references"] = json!(named);
        hint["generation"] = generation["key"].clone();
    }
    Ok(state::write(&file, &hint, HINT_BYTES, false)?)
}

/// Remember the `references` a command named to the session before its first edit, so the
/// edit's hint does not name them again until the context that holds them is gone. Returns
/// those of them this context was already given.
pub(crate) fn remember_references(
    root: &Path,
    session: &str,
    host: &str,
    references: &[String],
) -> Result<Vec<String>, Failure> {
    let file = hint_file(root, session, host)?;
    let Some(_lock) = state::lock(&file)? else {
        return Ok(Vec::new());
    };
    let previous = read_hint(&file)?;
    let generation = read_hint(&generation_file(&file))?;
    let key = generation["key"].as_str();
    let mut named = delivery::named_references(&previous, key);
    let (held, new): (Vec<String>, Vec<String>) = references
        .iter()
        .cloned()
        .partition(|reference| named.iter().any(|known| known == reference));
    if new.is_empty() {
        return Ok(held);
    }
    named.extend(new.into_iter().map(Value::from));
    let excess = named.len().saturating_sub(delivery::HINT_REFERENCES);
    named.drain(..excess);
    let mut hint = json!({"formatVersion": 1, "key": previous["key"],
        "emittedAt": previous["emittedAt"].as_u64().unwrap_or(0),
        "generation": generation["key"], "references": named});
    if previous["generation"].as_str() == key && previous["steps"].is_array() {
        hint["steps"] = previous["steps"].clone();
    }
    state::write(&file, &hint, HINT_BYTES, false)?;
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_paths_resolve_against_the_hook_directory_inside_the_project() {
        let root = Path::new("/work/project");
        let cwd = root.join("src");
        let file = |f| project_file(root, &cwd, f);
        assert_eq!(file(Some("a.py")).as_deref(), Some("src/a.py"));
        assert_eq!(
            file(Some("/work/project/src/../b.py")).as_deref(),
            Some("b.py")
        );
        assert_eq!(file(Some("../../other/c.md")), None);
        assert_eq!(file(Some("/work/projectx/c.md")), None);
        assert_eq!(file(Some("/elsewhere/notes.md")), None);
        assert_eq!(file(None).as_deref(), Some(""));
        assert_eq!(file(Some("")).as_deref(), Some(""));
    }

    struct Fixture {
        root: PathBuf,
        recorder: Recorder,
        hook: Operation,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn fixture(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("craft-hint-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();
        let recorder = Recorder::open(&root, Some("s1"), None);
        let hook = recorder.start("host.hook", None);
        Fixture {
            root,
            recorder,
            hook,
        }
    }

    fn routed(text: &str) -> Value {
        json!({"decision": "allow", "context": {"kind": "routing", "data": {"intent": text}}})
    }

    impl Fixture {
        /// Whether the hint survived reuse, or the reuse error.
        fn deliver(&mut self, settings: &Value, decision: &Value) -> Result<bool, String> {
            let mut decision = decision.clone();
            reuse_hint(
                &self.root,
                "s1",
                "codex",
                settings,
                &mut decision,
                &mut self.recorder,
                &self.hook,
            )
            .map_err(|failure| failure.message)?;
            Ok(decision.get("context").is_some())
        }
    }

    #[test]
    fn identical_hints_stay_quiet_until_scope_settings_or_generation_change() {
        let mut f = fixture("reuse");
        let settings = json!({"routing": {"dedupeHints": true}});
        assert_eq!(f.deliver(&settings, &routed("implement")), Ok(true));
        assert_eq!(f.deliver(&settings, &routed("implement")), Ok(false));
        let file = hint_file(&f.root, "s1", "codex").unwrap();
        let stored = std::fs::read_to_string(&file).unwrap();
        assert!(
            !stored.contains("implement"),
            "hint records keep no context text"
        );
        assert_eq!(f.deliver(&settings, &routed("review")), Ok(true));
        let changed = json!({"routing": {"dedupeHints": true}, "languages": ["python"]});
        assert_eq!(f.deliver(&changed, &routed("review")), Ok(true));
        assert_eq!(f.deliver(&changed, &routed("review")), Ok(false));
        let (root, hook) = (f.root.clone(), f.recorder.start("host.hook", None));
        invalidate_hint(&root, "s1", "codex", &mut f.recorder, &hook);
        assert_eq!(f.deliver(&changed, &routed("review")), Ok(true));
    }

    #[test]
    fn busy_or_unreadable_records_never_suppress_a_hint() {
        let mut f = fixture("busy");
        let settings = json!({"routing": {"dedupeHints": true}});
        assert_eq!(f.deliver(&settings, &routed("implement")), Ok(true));
        let file = hint_file(&f.root, "s1", "codex").unwrap();
        let held = state::lock(&file).unwrap().expect("free lock");
        assert_eq!(f.deliver(&settings, &routed("implement")), Ok(true));
        drop(held);
        std::fs::write(&file, "invalid").unwrap();
        assert!(f.deliver(&settings, &routed("implement")).is_err());
        let mut lock = file.as_os_str().to_owned();
        lock.push(".lock");
        assert!(!Path::new(&lock).exists(), "the reuse lock is released");
        std::fs::remove_file(&file).unwrap();
        #[cfg(unix)]
        {
            let missing = f.root.join("absent.json");
            std::os::unix::fs::symlink(&missing, &file).unwrap();
            assert!(f.deliver(&settings, &routed("implement")).is_err());
            assert!(!missing.exists());
        }
    }
}
