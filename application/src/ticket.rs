//! Work that starts from a ticket: the delivery Craft suggests for the facts the agent states
//! about it, the step the agent takes next on this host, and the delivery the user chose,
//! which the session keeps so the turn that finishes a planned change ends with a review offer.
use crate::failure::Failure;
use crate::session::read_record;
use craft_engine::ticket::facts;
use craft_engine::{routing, standards, ticket};
use craft_platform::state;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(crate) mod pickup;
pub(crate) mod review;

const RECORD_BYTES: usize = 8192;
/// How many paths and labels one decision reads.
const PATHS: usize = 256;
const LABELS: usize = 32;
/// How much guidance text one answer carries; a file that does not fit is named instead.
const GUIDANCE_BYTES: usize = 4096;

/// What the agent states about the ticket, from the command line.
pub struct Request<'a> {
    pub ticket: &'a str,
    /// The name of work with no ticket, in place of `ticket`.
    pub work: Option<&'a str>,
    pub criteria: Option<&'a str>,
    pub questions: Option<&'a str>,
    pub labels: &'a [String],
    pub paths: &'a [String],
    pub affects: &'a [String],
    pub host: Option<&'a str>,
    pub session: Option<&'a str>,
    /// The delivery the user chose: `plan` or `direct`.
    pub accept: Option<&'a str>,
    /// The user approved the ticket's work plan as it stands.
    pub approve: bool,
    /// No one can answer: the agent carries out the plan it wrote.
    pub proceed: bool,
    /// The agent stops the work with the plan written, for `reason`.
    pub stop: bool,
    pub reason: Option<&'a str>,
    /// `done` or `skip`: what became of the review a pull request is offered.
    pub review: Option<&'a str>,
    /// The commit that review covered.
    pub commit: Option<&'a str>,
    /// The response the tasks service's `task.read` gave the agent for this ticket.
    pub issue: Option<Value>,
}

/// What this process's environment says about who can answer: `CRAFT_UNATTENDED` and
/// `CLAUDE_CODE_SESSION_ATTENDED`. Read once by the `craft` process; a run in-process, as
/// tests are, reads none. Only the hook's reading counts: the host starts its hooks with the
/// environment the session started with, while the agent's own commands can set any.
static ENVIRONMENT: std::sync::OnceLock<(Option<String>, Option<String>)> =
    std::sync::OnceLock::new();

/// Read the attendance variables of this process's environment.
pub(crate) fn read_environment() {
    ENVIRONMENT.get_or_init(|| {
        let var = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        (var("CRAFT_UNATTENDED"), var("CLAUDE_CODE_SESSION_ATTENDED"))
    });
}

fn record_file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    Ok(state::file(root, "ticket.json", create, Some(session))?)
}

/// Where the session's hooks keep its record: a host opened in the main checkout runs them
/// there, while the agent's shell may be in a linked worktree. `root` unless only the main
/// checkout knows the session's ticket or, before any record, the session.
pub(crate) fn session_root(root: PathBuf, session: &str) -> PathBuf {
    let knows = |root: &Path, record: &str| {
        state::file(root, record, false, Some(session)).is_ok_and(|file| file.exists())
    };
    let Some(main) = state::canonical_root(&root)
        .ok()
        .and_then(|root| state::main_checkout(&root))
    else {
        return root;
    };
    for record in ["ticket.json", "manifest.json"] {
        if knows(&root, record) {
            return root;
        }
        if knows(&main, record) {
            return main;
        }
    }
    root
}

/// The session record's writer lock, waited for briefly: hooks of parallel tool calls and the
/// agent's command change it at once. Without it the change is still made, as a lost lock must
/// not stop a session.
fn locked(file: &Path) -> Option<state::Lock> {
    for _ in 0..40 {
        match state::lock(file) {
            Ok(Some(lock)) => return Some(lock),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)),
            Err(_) => return None,
        }
    }
    None
}

/// The decision for a ticket, or with `accept`, the user's choice recorded for the session.
pub fn run(root: &Path, settings: &Value, request: &Request) -> Result<Value, Failure> {
    if let Some(choice) = request.review {
        return review::record(root, request.session, choice, request.commit);
    }
    let named = match request.work {
        Some(_) if !request.ticket.trim().is_empty() => {
            return Err("ticket takes --ticket or --work, not both".into());
        }
        Some(name) => ticket::work_reference(name.trim()).ok_or(
            "--work takes a short name of letters, digits, '-', '_' or '.' for work with no ticket",
        )?,
        None => request.ticket.trim().to_owned(),
    };
    let reference = named.as_str();
    if reference.is_empty() || !craft_engine::values::line_text(reference, 512) {
        return Err(
            "ticket requires --ticket with the issue URL or key, or --work with a name for work with no ticket"
                .into(),
        );
    }
    let linked = match &request.issue {
        Some(response) => Some(link(root, settings, reference, response, request.session)?),
        None => None,
    };
    let with_issue = |mut result: Value| {
        if let Some(linked) = &linked {
            result["issue"] = linked.clone();
        }
        result
    };
    let attendance = request.session.map_or_else(
        || ticket::attendance(None, None, None),
        |session| attended(root, session),
    );
    if [
        request.approve,
        request.proceed,
        request.stop,
        request.accept.is_some(),
    ]
    .iter()
    .filter(|chosen| **chosen)
    .count()
        > 1
    {
        return Err("ticket takes one of --accept, --approve, --proceed and --stop".into());
    }
    if request.approve {
        return approve(root, reference, request.session, request.host).map(with_issue);
    }
    if request.proceed {
        return proceed(root, reference, request.session, request.host, &attendance)
            .map(with_issue);
    }
    if request.stop {
        return stop(
            root,
            reference,
            request.session,
            request.reason,
            &attendance,
        )
        .map(with_issue);
    }
    if let Some(choice) = request.accept {
        // Where Craft sees the user's answers, only they choose to skip the plan.
        let source = match request.session {
            Some(session) if choice == "direct" => {
                let record = record_file(root, session, false)
                    .and_then(|file| read_record(&file, RECORD_BYTES))
                    .unwrap_or(Value::Null);
                pickup::direct_source(&record, reference, attendance.unattended)?
            }
            _ => "agent",
        };
        return accept(
            root,
            settings,
            reference,
            choice,
            request.session,
            request.host,
            source,
        )
        .map(with_issue);
    }
    if request
        .criteria
        .is_some_and(|criteria| !matches!(criteria, "clear" | "unclear" | "missing"))
        || (linked.is_none() && request.criteria.is_none())
    {
        return Err("ticket requires --criteria clear, unclear or missing".into());
    }
    if request.paths.len() > PATHS || request.labels.len() > LABELS {
        return Err(format!("ticket reads at most {PATHS} paths and {LABELS} labels").into());
    }
    // What the tracker's read and Git show; the agent states only the rest.
    let task = match &request.issue {
        Some(response) if linked.is_some() => {
            Some(craft_engine::services::translate(settings, "task.read", response)?["task"].take())
        }
        _ => None,
    };
    let tracked = task.as_ref().map(|task| issue_paths(root, task));
    let facts = facts::facts(
        &facts::Read {
            task: task.as_ref(),
            tracked: tracked.as_ref().and_then(|t| t.as_deref()),
        },
        &facts::Stated {
            criteria: request.criteria,
            labels: request.labels,
            paths: request.paths,
        },
    );
    let Some(criteria) = facts["criteria"]["value"].as_str() else {
        // The read lists no criteria: the agent says whether they are clear.
        let mut command = format!(
            "{} ticket {} --issue-data <file> --criteria clear|unclear|missing --questions <n> [--path <file>]... [--affects schema|config|state|hooks|api]...",
            crate::craft(),
            ticket::selector(reference)
        );
        if let Some(session) = request.session {
            command.push_str(&format!(" --session {session}"));
        }
        if let Some(host) = request.host {
            command.push_str(&format!(" --host {host}"));
        }
        return Ok(with_issue(json!({
            "ticket": reference, "linked": true, "facts": facts, "ask": ["criteria"],
            "next": format!(
                "The issue lists no acceptance criteria Craft can read ({}). Read it and decide again with `{command}`; its labels, state and named files are taken from the read again.",
                facts["criteria"]["unavailable"].as_str().unwrap_or("none read")
            ),
        })));
    };
    let strings = |fact: &Value| -> Vec<String> {
        fact["value"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect()
    };
    let labels = strings(&facts["labels"]);
    let paths: Vec<String> = strings(&facts["paths"]).into_iter().take(PATHS).collect();
    let questions = match request.questions {
        None => 0,
        Some(count) => count
            .parse::<usize>()
            .map_err(|_| "--questions must be a whole number")?,
    };
    let modules = modules(settings, &paths)?;
    let mut contracts: Vec<Value> = paths
        .iter()
        .filter_map(|path| Some(json!({"path": path, "kind": ticket::contract(path)?})))
        .collect();
    contracts.extend(
        request
            .affects
            .iter()
            .map(|kind| json!({"kind": kind, "stated": true})),
    );
    let kinds: Vec<String> = contracts
        .iter()
        .filter_map(|contract| contract["kind"].as_str().map(str::to_owned))
        .collect();
    let stated = ticket::Facts {
        criteria,
        questions,
        labels: &labels,
        modules: &modules,
        contracts: &kinds,
        status: linked.as_ref().and_then(|issue| issue["status"].as_str()),
    };
    let picked = request
        .session
        .is_some_and(|session| pickup::waits(root, session));
    let mut decision = ticket::decide(&stated);
    if attendance.unattended && !has_plan(root, reference, request.session) {
        let declared = !routing::modules(settings).is_empty();
        decision = ticket::unattended(decision, &stated, &paths, declared);
    }
    if let Some(session) = request.session {
        decision = remember_intake(
            root,
            session,
            reference,
            decision,
            &ticket::intake_digest(&stated),
            questions,
            &attendance,
        )?;
    }
    let line = ticket::line(&decision);
    // The session keeps the user's choice; without one, the agent carries the review offer.
    let keep = |then: &str| match request.session {
        Some(session) => {
            let host = request
                .host
                .map(|host| format!(" --host {host}"))
                .unwrap_or_default();
            let accept = |choice| {
                format!(
                    "craft ticket {} --accept {choice} --session {session}{host}",
                    ticket::selector(reference)
                )
            };
            format!("{then} run `{}` or `{}`.", accept("plan"), accept("direct"))
        }
        None => format!(
            "If they choose the plan, {}.",
            ticket::review_offer("the change", &crate::hook::reviewer(request.host))
        ),
    };
    let tool = request.host.and_then(crate::hook::question_tool);
    let retried = decision.get("retried").map_or(String::new(), |_| {
        " This intake repeats an earlier one with fewer questions and nothing new, so the earlier block stays; an answer from the user or changed facts lift it.".to_owned()
    });
    let next = match (decision["mode"].as_str(), tool.as_deref()) {
        (Some(mode @ ("plan" | "ask")), _) if attendance.unattended => {
            let blocked = if decision["finished"] == true {
                "Whether the finished issue's work is still to be done is a question only someone else can answer"
            } else {
                "The ticket's open questions block the work"
            };
            unattended_step(
                root,
                settings,
                reference,
                mode,
                blocked,
                request,
                &attendance,
            )?
        }
        (Some("plan"), Some(tool)) => format!(
            "Ask the user with {tool} before editing any file: question \"{}\", options \"{} (Recommended)\" (plan, implement, then a review offer) and \"{}\", in the user's language with the question's last mark and the option numbers kept. {}",
            question(reference, &line),
            ticket::pickup::PLAN_FIRST,
            ticket::pickup::DIRECT,
            keep("With their answer,")
        ),
        // Work on a tracker's issue is the user's to choose, however small it looks.
        (Some("direct"), tool) if (request.work.is_none() || picked) && !attendance.unattended => {
            format!(
                "Ask the user{} before editing any file: question \"{}\", options \"{}\" and \"{} (Recommended)\", in the user's language with the question's last mark and the option numbers kept. {}",
                tool.map_or(" in your reply".to_owned(), |tool| format!(" with {tool}")),
                question(reference, &line),
                ticket::pickup::PLAN_FIRST,
                ticket::pickup::DIRECT,
                keep("With their answer,")
            )
        }
        (Some("plan"), None) => format!(
            "Tell the user this line as is and ask in your reply whether to plan first: {line}. Edit no file until they answer. {}",
            keep("With their answer,")
        ),
        (Some("ask"), _) if decision["finished"] == true => format!(
            "Ask the user{} whether this work is still to be done, before editing any file: {line}. If they go on, decide again with the same `craft ticket` command without `--issue-data`; the issue stays linked. Otherwise stop.",
            tool.as_deref()
                .map(|tool| format!(" with {tool}"))
                .unwrap_or_default()
        ),
        (Some("ask"), _) => format!(
            "Ask the user the open questions{} and edit no file until they are answered; then decide again with `craft ticket`.",
            tool.map(|tool| format!(" with {tool}")).unwrap_or_default()
        ),
        _ => {
            // Craft decided and the user was asked nothing, so the decision is kept here: no
            // command of the agent's records a choice as the user's.
            if request.session.is_some() {
                accept(
                    root,
                    settings,
                    reference,
                    "direct",
                    request.session,
                    request.host,
                    BY_CRAFT,
                )?;
                if let Some(session) = request.session {
                    let file = record_file(root, session, true)?;
                    let mut record = read_record(&file, RECORD_BYTES)?;
                    record[SCOPE] = json!(modules);
                    state::write(&file, &record, RECORD_BYTES, false)?;
                }
            }
            let (shown, read) = edit_guidance(root, settings, request, &paths);
            let guidance = guidance_step(!shown.is_empty(), &read);
            if !shown.is_empty() {
                decision["guidance"] = json!(shown);
            }
            if !read.is_empty() {
                decision["read"] = json!(read);
            }
            format!("Tell the user this line as is, then implement directly: {line}.{guidance}")
        }
    };
    let next = format!("{next}{retried}");
    decision["attendance"] =
        json!({"unattended": attendance.unattended, "source": attendance.source});
    decision["ticket"] = json!(reference);
    decision["modules"] = json!(modules);
    decision["contracts"] = json!(contracts);
    decision["line"] = json!(line);
    decision["next"] = json!(next);
    decision["facts"] = facts;
    Ok(with_issue(decision))
}

/// The installed guidance for editing `paths`, which the first edit's hint would name once the
/// file is already written: `{path, text}` of the files that fit in `GUIDANCE_BYTES`, so the
/// agent needs no further call for them, and the paths of the others. What this context was
/// already given is left out. Best effort, as that hint is: a route or a record that fails
/// leaves it to the hint.
fn edit_guidance(
    root: &Path,
    settings: &Value,
    request: &Request,
    paths: &[String],
) -> (Vec<Value>, Vec<String>) {
    if paths.is_empty() || settings["routing"]["editHints"] != true {
        return Default::default();
    }
    let files: Vec<Value> = paths.iter().map(|path| json!(path)).collect();
    let Ok(mut plan) = routing::route(
        settings,
        &routing::Request {
            packages: None,
            intent: Some("implement"),
            files: &files,
            risks: &[],
            host: request.host.unwrap_or_default(),
            delegate: false,
            task: None,
            verification_mode: None,
            artifact: None,
        },
    ) else {
        return Default::default();
    };
    crate::guidance::locate_guidance(&mut plan, &crate::guidance::hook_package_roots());
    let mut located: Vec<(String, String)> = plan["paths"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(reference, path)| Some((reference.clone(), path.as_str()?.to_owned())))
        .take(craft_engine::delivery::HINT_REFERENCES)
        .collect();
    if let (Some(session), Some(host), false) = (request.session, request.host, located.is_empty())
    {
        let references: Vec<String> = located.iter().map(|(name, _)| name.clone()).collect();
        // Unrecorded, the edit's hint names them once more.
        if let Ok(held) =
            crate::hook::delivery::remember_references(root, session, host, &references)
        {
            located.retain(|(name, _)| !held.contains(name));
        }
    }
    let (mut shown, mut read, mut left) = (Vec::new(), Vec::new(), GUIDANCE_BYTES);
    for (_, path) in located {
        let text = craft_platform::files::read_bounded(Path::new(&path), left)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok());
        match text {
            Some(text) => {
                left -= text.len();
                shown.push(json!({"path": path, "text": text}));
            }
            None => read.push(path),
        }
    }
    (shown, read)
}

/// The step that has the agent use the guidance `shown` with this answer and read `files`
/// before it edits, in a call it makes anyway.
fn guidance_step(shown: bool, files: &[String]) -> String {
    let mut step = String::new();
    if shown {
        step.push_str(
            " The guidance for these files comes with this answer; do not open it again.",
        );
    }
    if !files.is_empty() {
        let named: Vec<String> = files.iter().map(|file| format!("`{file}`")).collect();
        step.push_str(&format!(
            " Before the first edit, read {} in the same call as the files you change.",
            named.join(" and ")
        ));
    }
    step
}

/// Most bytes `git ls-tree` may answer with for the paths an issue names.
const LISTED_BYTES: usize = 64 * 1024;

/// The files and folders the issue's title and body name that Git tracks at `HEAD`, relative
/// to `root`; `None` when Git gave no answer.
fn issue_paths(root: &Path, task: &Value) -> Option<Vec<String>> {
    let text = format!(
        "{}\n{}",
        task["title"].as_str().unwrap_or_default(),
        task["body"].as_str().unwrap_or_default()
    );
    let named = facts::named_paths(&text);
    if named.is_empty() {
        return Some(Vec::new());
    }
    let mut args = vec!["ls-tree", "-z", "HEAD", "--"];
    args.extend(named.iter().map(String::as_str));
    let listed = craft_platform::process::git(root, &args, LISTED_BYTES).ok()??;
    // `<mode> <type> <object>\t<path>`; a folder is written with a trailing `/`.
    let listed: Vec<String> = listed
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let entry = String::from_utf8_lossy(entry);
            let (meta, path) = entry.split_once('\t')?;
            Some(match meta.split(' ').nth(1) {
                Some("tree") => format!("{path}/"),
                _ => path.to_owned(),
            })
        })
        .collect();
    Some(facts::tracked(&named, &listed))
}

/// A linked issue with its acceptance criteria: 32 of up to 512 UTF-16 units each.
const ISSUE_BYTES: usize = 64 * 1024;

/// A read the hint spells out in full; a longer one is named by the `craft operation` that
/// plans it.
const READ_LINE: usize = 200;

/// How the agent reads the issue `reference` names through the configured tasks setup, for
/// the intake hint: ` with <the read> (save …)`. `None` without a setup that reads issues.
pub(crate) fn read_step(settings: &Value, reference: &str) -> Option<String> {
    read_with(settings, reference)
        .map(|with| format!("{with} (save the JSON it returns to a file for `--issue-data`)"))
}

/// How the agent reads the issue `reference` names through the configured tasks setup:
/// ` with <the read>`. `None` without a setup that reads issues.
pub(crate) fn read_with(settings: &Value, reference: &str) -> Option<String> {
    let id = ticket::issue_id(reference)?;
    let plan = craft_engine::services::plan(settings, "task.read", &json!({"id": id})).ok()?;
    plan.get("response")?;
    let how = match plan["tool"].as_str() {
        Some(tool) => format!(
            "the `{tool}` tool of the `{}` MCP server with `{}`",
            plan["server"].as_str().unwrap_or("configured"),
            plan["arguments"]
        ),
        None => {
            let words: Vec<String> = std::iter::once(plan["command"].as_str()?.to_owned())
                .chain(
                    plan["args"]
                        .as_array()?
                        .iter()
                        .filter_map(|arg| arg.as_str().map(shell_word)),
                )
                .collect();
            let line = words.join(" ");
            if line.len() <= READ_LINE {
                format!("`{line}`")
            } else {
                format!(
                    "the read `craft operation --operation task.read --params '{{\"id\":\"{id}\"}}'` plans"
                )
            }
        }
    };
    Some(format!(" with {how}"))
}

/// `word` as one POSIX shell word.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./:=,@%+-".contains(&b));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    }
}

fn issue_file(root: &Path, session: &str, create: bool) -> Result<PathBuf, Failure> {
    Ok(state::file(root, "issue.json", create, Some(session))?)
}

/// Keep the issue `reference` names, as its tracker returned it, for the session: the task the
/// session starts and the review it prepares carry it.
fn link(
    root: &Path,
    settings: &Value,
    reference: &str,
    response: &Value,
    session: Option<&str>,
) -> Result<Value, Failure> {
    let session = session.ok_or("--issue-data requires --session")?;
    let mut linked = craft_engine::services::issue(settings, reference, response)?;
    linked["linkedAt"] = json!(crate::telemetry::now_ms());
    let mut record = json!({"formatVersion": 1});
    record["issue"] = linked.clone();
    state::write(
        &issue_file(root, session, true)?,
        &record,
        ISSUE_BYTES,
        false,
    )?;
    Ok(linked)
}

/// The issue the session linked last, `None` without one or when it cannot be read.
pub(crate) fn linked_issue(root: &Path, session: &str) -> Option<Value> {
    let file = issue_file(root, session, false).ok()?;
    let record = read_record(&file, ISSUE_BYTES).ok()?;
    record
        .get("issue")
        .filter(|issue| issue.is_object())
        .cloned()
}

/// The modules `paths` fall under, where a folder ends with `/`. Where the project declares
/// none, each top-level folder counts as one; a file at the root belongs to none. Tests of the
/// change go with the code they test: a test folder such as `test/` beside `src/` is not a
/// second module, unless the change touches tests only. Where the project declares no modules,
/// a document such as the specification goes with the other files too.
fn modules(settings: &Value, paths: &[String]) -> Result<Vec<String>, Failure> {
    let code: Vec<&String> = paths
        .iter()
        .filter(|path| !standards::change::test_file(path))
        .collect();
    let selected: Vec<&String> = if code.is_empty() {
        paths.iter().collect()
    } else {
        code
    };
    let undeclared = routing::modules(settings).is_empty();
    let document = |path: &str| standards::change::document(path);
    let selected: Vec<&String> = if undeclared && selected.iter().any(|path| !document(path)) {
        selected
            .into_iter()
            .filter(|path| !document(path))
            .collect()
    } else {
        selected
    };
    // A folder is written with a trailing `/`; at the root it is a module of its own.
    let files: Vec<Value> = selected
        .iter()
        .map(|path| json!(path.trim_end_matches('/')))
        .collect();
    let folder = |file: &str| {
        selected
            .iter()
            .any(|path| path.ends_with('/') && path.trim_end_matches('/') == file)
    };
    let scope = routing::scope(settings, &files)?;
    let mut names: Vec<String> = if undeclared {
        scope
            .files
            .iter()
            .filter_map(|file| match file.split_once('/') {
                Some((top, _)) => Some(top.to_owned()),
                None => folder(file).then(|| file.to_owned()),
            })
            .collect()
    } else {
        scope
            .modules
            .iter()
            .filter_map(|module| module["name"].as_str().map(str::to_owned))
            .collect()
    };
    names.sort();
    names.dedup();
    Ok(names)
}

/// Keep the user's choice for the session. A planned change is recorded as a work plan the
/// user approves before any file is edited, and ends with a review offer.
fn accept(
    root: &Path,
    settings: &Value,
    reference: &str,
    choice: &str,
    session: Option<&str>,
    host: Option<&str>,
    source: &str,
) -> Result<Value, Failure> {
    if !matches!(choice, "plan" | "direct") {
        return Err("--accept takes plan or direct".into());
    }
    let session = session
        .filter(|session| !session.is_empty())
        .ok_or("--accept requires --session")?;
    let mut record = json!({"formatVersion": 1, "ticket": reference, "delivery": choice,
        "source": source, "acceptedAt": crate::telemetry::now_ms()});
    // What the session's hooks saw before this command ran stays evidence of who approves.
    if let Ok(earlier) =
        record_file(root, session, false).and_then(|f| read_record(&f, RECORD_BYTES))
    {
        for key in [
            HOOKS_SEEN,
            ANSWERS_SEEN,
            AGENT_APPROVAL,
            WORK_OFFERED,
            INTAKE,
            ATTENDANCE,
            SAID,
            review::OFFER,
            review::REVIEWED,
        ] {
            if let Some(seen) = earlier.get(key) {
                record[key] = seen.clone();
            }
        }
    }
    if choice == "direct" {
        state::write(
            &record_file(root, session, true)?,
            &record,
            RECORD_BYTES,
            false,
        )?;
        let next = "Implement with craft-delivery:apply-change and verify against the ticket's acceptance criteria.";
        return Ok(
            json!({"ticket": reference, "delivery": choice, "recorded": true, "next": next}),
        );
    }
    let plan = ticket::plan_id(reference);
    record["plan"] = json!(plan);
    // What the worktree holds now is not a change made while the plan waits for approval.
    crate::hook::stop_review::approval_baseline(root, session, settings)?;
    state::write(
        &record_file(root, session, true)?,
        &record,
        RECORD_BYTES,
        false,
    )?;
    let saved = crate::plan::read(root, &plan).ok().flatten();
    let write = plan_write(reference, &plan, session, saved.as_ref());
    let observed = host.and_then(|host| observed_approval_tool(host, &record));
    let next = format!(
        "{write} Then {} Edits wait for that approval.",
        approval_step(
            reference,
            session,
            &plan,
            saved.as_ref().and_then(|s| s["revision"].as_u64()),
            host,
            observed.as_deref()
        )
    );
    Ok(
        json!({"ticket": reference, "delivery": choice, "recorded": true, "plan": plan, "next": next}),
    )
}

/// How the agent records the ticket's plan: changes to the one saved, or a new one.
fn plan_write(reference: &str, plan: &str, session: &str, saved: Option<&Value>) -> String {
    match saved {
        Some(saved) => format!(
            "Plan {plan} exists (revision {}): read it with `craft plan --plan {plan} --session {session}` and change it with `craft plan-update --plan {plan} --expected-revision {} --data <changes.json>` where the ticket needs it.",
            saved["revision"], saved["revision"]
        ),
        None => format!(
            "Plan with craft-delivery:plan-change and record it with `craft plan-create --plan {plan}{} --goal \"<outcome>\" --data <tasks.json>`, tasks as {{\"tasks\": [{{\"id\": \"t1\", \"goal\": \"<outcome>\", \"dependsOn\": [], \"files\": [\"<file it changes>\"], \"acceptance\": [\"<observable check>\"]}}]}}: `dependsOn`, `files` and `acceptance` are lists; a running task is told of files changed outside its `files`.",
            ticket::plan_reference(reference)
                .map(|linked| format!(" --reference {linked}"))
                .unwrap_or_default()
        ),
    }
}

/// Issues the session read since its last delivery decision: `{issues, at}`.
const PICKUP: &str = "pickup";
/// The user's answer to the delivery question: `{ticket, choice, at}`.
const ANSWER: &str = "answer";
/// When the user last wrote a prompt after an intake.
const SAID: &str = "saidAt";
/// Set once a hook on a host whose question tool Craft reads saw the session's tool calls:
/// from then on the user's answers reach Craft.
const ANSWERS_SEEN: &str = "answersSeen";
/// A branch or worktree was created since the last delivery decision.
const BRANCHED: &str = "branched";
/// The modules of work Craft decided as direct by itself.
const SCOPE: &str = "scope";
/// The source of a delivery Craft decided and asked no one about.
const BY_CRAFT: &str = "craft";

/// The question that asks how to deliver `reference`, naming it so its answer is known.
fn question(reference: &str, line: &str) -> String {
    format!(
        "{line}. Plan first or implement directly? {}",
        ticket::pickup::delivery_mark(reference)
    )
}

/// The session's last intake: its ticket, decision, the digest of the facts it decided on,
/// its question count, when it was made, how often it was repeated with fewer questions and
/// nothing new, and when the user last answered in the session.
const INTAKE: &str = "intake";

/// The decision for this intake against the session's earlier one, recorded for the next.
/// An intake that repeats an earlier block with fewer questions and nothing new, while no
/// answer reached the session, keeps that block and counts the retry.
fn remember_intake(
    root: &Path,
    session: &str,
    reference: &str,
    mut decision: Value,
    digest: &str,
    questions: usize,
    attendance: &ticket::Attendance,
) -> Result<Value, Failure> {
    let file = record_file(root, session, true)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record.is_null() {
        record = json!({"formatVersion": 1});
    }
    let earlier = record[INTAKE].take();
    let same = earlier["ticket"] == reference;
    // Only someone who can answer gives an answer; a prompt or a question tool's answer after
    // the earlier intake is one.
    let answered = !attendance.unattended
        && earlier["answeredAt"]
            .as_i64()
            .zip(earlier["at"].as_i64())
            .is_some_and(|(answer, at)| answer >= at);
    let now = crate::telemetry::now_ms();
    record[INTAKE] = if same && ticket::retried(&earlier, digest, questions, answered) {
        let retries = earlier["retries"].as_u64().unwrap_or(0) + 1;
        let mut reasons = earlier["reasons"].as_array().cloned().unwrap_or_default();
        reasons.push(json!("asked again with fewer questions and nothing new"));
        decision = json!({"mode": "ask", "reasons": reasons, "retried": retries});
        let mut kept = earlier;
        kept["retries"] = json!(retries);
        kept["retriedAt"] = json!(now);
        kept
    } else {
        json!({"ticket": reference, "mode": decision["mode"], "reasons": decision["reasons"],
            "finished": decision["finished"] == true, "digest": digest,
            "questions": questions, "at": now})
    };
    state::write(&file, &record, RECORD_BYTES, false)?;
    Ok(decision)
}

/// Whether `reference` has a plan already: one written for it, or chosen in this session.
/// That plan is what someone may have approved, so it is carried out and not passed over.
fn has_plan(root: &Path, reference: &str, session: Option<&str>) -> bool {
    // A plan that cannot be read is still a plan.
    crate::plan::read(root, &ticket::plan_id(reference)).map_or(true, |plan| plan.is_some())
        || session.is_some_and(|session| chose_plan(root, reference, session))
}

fn chose_plan(root: &Path, reference: &str, session: &str) -> bool {
    record_file(root, session, false)
        .and_then(|file| read_record(&file, RECORD_BYTES))
        .is_ok_and(|record| record["ticket"] == reference && record["delivery"] == "plan")
}

/// The step for a plan-first or blocked decision when no one can answer: never a question.
/// A plan is written and carried out, or the work stops with it written and says why; open
/// questions the work needs still block it. Nothing a person must allow is granted.
fn unattended_step(
    root: &Path,
    settings: &Value,
    reference: &str,
    mode: &str,
    blocked: &str,
    request: &Request,
    attendance: &ticket::Attendance,
) -> Result<String, Failure> {
    let who = format!(
        "No one can answer in this session ({}): ask nothing and wait for no approval.",
        attendance.source
    );
    let bounds = "Commits, pushes and publishing still need their own authorization.";
    let selector = ticket::selector(reference);
    let Some(session) = request.session else {
        return Ok(match mode {
            "plan" => format!(
                "{who} Write the plan in your reply, then carry it out; or, when the work needs a decision only someone else can make, stop with the plan written and end your reply with why it stopped. {bounds}"
            ),
            _ => format!(
                "{who} {blocked}: edit no file and end your reply with the questions and why the work waits."
            ),
        });
    };
    let stop = format!("`craft ticket {selector} --stop --reason \"<why>\" --session {session}`");
    if mode != "plan" {
        return Ok(format!(
            "{who} {blocked}: edit no file, run {stop} and end your reply with the questions and why the work waits."
        ));
    }
    // The plan choice no one can make is recorded as made, so the session keeps it; a choice
    // already recorded keeps what was carried out or stopped since.
    if !chose_plan(root, reference, session) {
        accept(
            root,
            settings,
            reference,
            "plan",
            Some(session),
            request.host,
            BY_CRAFT,
        )?;
    }
    let plan = ticket::plan_id(reference);
    let saved = crate::plan::read(root, &plan).ok().flatten();
    Ok(format!(
        "{who} {} Then carry it out: run `craft ticket {selector} --proceed --session {session}` and follow its next step. When the work needs a decision only someone else can make, stop with the plan written instead: run {stop} and end your reply with the plan, why it stopped and the decision it waits for. {bounds}",
        plan_write(reference, &plan, session, saved.as_ref())
    ))
}

/// No one can answer: the agent carries out the ticket's plan as it stands. Recorded as
/// carried out unattended, never as the user's approval; a session someone can answer is
/// refused, as its plan waits for them.
fn proceed(
    root: &Path,
    reference: &str,
    session: Option<&str>,
    host: Option<&str>,
    attendance: &ticket::Attendance,
) -> Result<Value, Failure> {
    let session = session
        .filter(|session| !session.is_empty())
        .ok_or("--proceed requires --session")?;
    if !attendance.unattended {
        return Err(format!(
            "someone can answer in this session ({}); ask the user to approve the plan instead",
            attendance.source
        )
        .into());
    }
    let file = record_file(root, session, false)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record["ticket"] != reference || record["delivery"] != "plan" {
        return Err(format!(
            "no planned delivery of {reference} in this session; run `craft ticket {} --accept plan --session {session}` first",
            ticket::selector(reference)
        )
        .into());
    }
    let plan = record["plan"]
        .as_str()
        .map_or_else(|| ticket::plan_id(reference), str::to_owned);
    let saved = crate::plan::read(root, &plan)?.ok_or_else(|| {
        format!("no plan {plan} yet; record it with `craft plan-create --plan {plan}` first")
    })?;
    let digest = craft_engine::plan::approval(&saved).ok_or_else(|| {
        format!("plan {plan} has no tasks to carry out; add them with `craft plan-update`")
    })?;
    if let Some(fields) = record.as_object_mut() {
        fields.remove(STOPPED);
    }
    record[PROCEEDED] = json!({"revision": saved["revision"], "digest": digest,
        "source": attendance.source, "at": crate::telemetry::now_ms()});
    state::write(&file, &record, RECORD_BYTES, false)?;
    Ok(
        json!({"ticket": reference, "plan": plan, "proceeded": record[PROCEEDED],
        "next": implement_step(session, &plan, host)}),
    )
}

/// The work stops for `reason`, the plan written when there is one; the session keeps why.
fn stop(
    root: &Path,
    reference: &str,
    session: Option<&str>,
    reason: Option<&str>,
    attendance: &ticket::Attendance,
) -> Result<Value, Failure> {
    let session = session
        .filter(|session| !session.is_empty())
        .ok_or("--stop requires --session")?;
    let reason = reason
        .map(str::trim)
        .filter(|reason| !reason.is_empty() && craft_engine::values::line_text(reason, 512))
        .ok_or("--stop requires --reason with one line saying why")?;
    let file = record_file(root, session, true)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record.is_null() {
        record = json!({"formatVersion": 1});
    }
    // The plan written so far, when the session planned this ticket and recorded one.
    let written = (record["ticket"] == reference && record["delivery"] == "plan")
        .then(|| record["plan"].as_str())
        .flatten()
        .and_then(|plan| Some((plan.to_owned(), crate::plan::read(root, plan).ok()??)));
    let (plan, revision) = match &written {
        Some((plan, saved)) => (Some(plan.clone()), Some(saved["revision"].clone())),
        None => (None, None),
    };
    if let Some(fields) = record.as_object_mut() {
        fields.remove(PROCEEDED);
    }
    record[STOPPED] = json!({"ticket": reference, "reason": reason, "plan": plan,
        "revision": revision, "source": attendance.source, "at": crate::telemetry::now_ms()});
    state::write(&file, &record, RECORD_BYTES, false)?;
    let written = plan.map_or(String::new(), |plan| format!(" and plan {plan}"));
    Ok(json!({"ticket": reference, "stopped": record[STOPPED],
        "next": format!("End your reply with why the work stopped{written}: {reason}.")}))
}

/// The ticket's plan, carried out where no one could approve it: its revision, digest, what
/// said no one could answer and when.
const PROCEEDED: &str = "proceeded";
/// Work stopped with its reason, and the plan written when there was one.
const STOPPED: &str = "stopped";

/// What the session's hooks read of who can answer, from the environment the host started
/// them with: `{host, declared, claude}`. Absent when nothing declared it.
const ATTENDANCE: &str = "attendance";

/// Who can answer in `session`, from what its hooks recorded; a session they recorded nothing
/// for, or whose record cannot be read, keeps asking. A command's own environment is never
/// read: the agent could set it.
fn attended(root: &Path, session: &str) -> ticket::Attendance {
    let record = record_file(root, session, false)
        .and_then(|file| read_record(&file, RECORD_BYTES))
        .unwrap_or(Value::Null);
    let seen = &record[ATTENDANCE];
    ticket::attendance(
        seen["declared"].as_str(),
        seen["host"].as_str(),
        seen["claude"].as_str(),
    )
}

/// A hook of `session` on `host` records what its environment declares about who can answer:
/// at a session start, and at a prompt when nothing is recorded yet. A start with nothing
/// declared clears an earlier record, as a session resumed by a person. Nothing is written
/// when nothing changes.
pub(crate) fn note_attendance(
    root: &Path,
    session: &str,
    host: &str,
    start: bool,
) -> Result<(), Failure> {
    let Some((declared, claude)) = ENVIRONMENT.get() else {
        return Ok(());
    };
    let seen = (declared.is_some() || claude.is_some())
        .then(|| json!({"host": host, "declared": declared, "claude": claude}));
    // A session with no state yet and nothing declared has nothing to clear.
    let file = match record_file(root, session, seen.is_some()) {
        Ok(file) => file,
        Err(_) if seen.is_none() => return Ok(()),
        Err(failure) => return Err(failure),
    };
    let mut record = read_record(&file, RECORD_BYTES).unwrap_or(Value::Null);
    if !start && record.get(ATTENDANCE).is_some() {
        return Ok(());
    }
    if record.get(ATTENDANCE) == seen.as_ref() {
        return Ok(());
    }
    match seen {
        Some(seen) => {
            if record.is_null() {
                record = json!({"formatVersion": 1});
            }
            record[ATTENDANCE] = seen;
        }
        None => {
            if let Some(fields) = record.as_object_mut() {
                fields.remove(ATTENDANCE);
            }
        }
    }
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// A prompt or a question tool's answer reached the session after its last intake: an
/// intake repeated from now on is reassessed, not held.
pub(crate) fn heard(root: &Path, session: &str, prompt: bool) -> Result<(), Failure> {
    let Ok(file) = record_file(root, session, false) else {
        return Ok(());
    };
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    let intake = record[INTAKE].is_object();
    if !intake && !(prompt && record[review::OFFER].is_object()) {
        return Ok(());
    }
    let now = crate::telemetry::now_ms();
    if intake {
        record[INTAKE]["answeredAt"] = json!(now);
    }
    if prompt {
        record[SAID] = json!(now);
    }
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// The host's own tool whose answer Craft records as the plan's approval in this session: the
/// planning table makes the host's path active and the session's hooks are seen to run.
/// Otherwise the approval is recorded by command.
fn observed_approval_tool(host: &str, record: &Value) -> Option<String> {
    (record[HOOKS_SEEN] == true)
        .then(|| crate::hook::host_path(host, "approval"))
        .flatten()
}

/// How the agent gets the user's approval of the plan on this host and how it is recorded:
/// from the answer to the host's own question when Craft observes it (`observed`), otherwise
/// by the agent's command. One path only, so the agent is never asked for both.
fn approval_step(
    reference: &str,
    session: &str,
    plan: &str,
    revision: Option<u64>,
    host: Option<&str>,
    observed: Option<&str>,
) -> String {
    if let Some(tool) = observed {
        let (question, named) = match revision {
            Some(revision) => (ticket::approval_question(plan, revision), ""),
            None => (
                ticket::approval_question(plan, "<revision>"),
                " with the plan's current revision",
            ),
        };
        return format!(
            "show the user the plan and ask with {tool} the question \"{question}\"{named}, options \"1. {}\" and \"2. Change the plan\", in the user's language with the question's last mark and the option numbers kept, unless they already approved this revision. Craft records the approval from their answer; run no approval command. Once it is approved: {}",
            ticket::APPROVE,
            implement_step(session, plan, host)
        );
    }
    let asked = match host.and_then(crate::hook::question_tool) {
        Some(tool) => format!("ask the user with {tool} to approve the plan"),
        None => "ask the user in your reply to approve the plan".to_owned(),
    };
    format!(
        "show the user the plan and {asked}, unless they already approved this plan; with their approval run `craft ticket {} --approve --session {session}`.",
        ticket::selector(reference)
    )
}

/// How the approved plan is implemented, task by task, and the review offered at the end.
fn implement_step(session: &str, plan: &str, host: Option<&str>) -> String {
    format!(
        "Implement with craft-delivery:apply-change: claim each task with `craft task-start --session {session} --plan {plan} --ready` and finish it with `craft task-step --session {session} --stage verify --target \"<task>\" --approach \"<how>\" --evidence \"<check run>\" --outcome passed --result \"<what changed>\" --complete`. When the change is done, {}.",
        ticket::review_offer("the change", &crate::hook::reviewer(host))
    )
}

/// Record the user's approval of the ticket's plan as it stands now. A plan changed later
/// needs approval again.
fn approve(
    root: &Path,
    reference: &str,
    session: Option<&str>,
    host: Option<&str>,
) -> Result<Value, Failure> {
    let session = session
        .filter(|session| !session.is_empty())
        .ok_or("--approve requires --session")?;
    let file = record_file(root, session, false)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record["ticket"] != reference || record["delivery"] != "plan" {
        return Err(format!(
            "no planned delivery of {reference} in this session; run `craft ticket {} --accept plan --session {session}` first",
            ticket::selector(reference)
        )
        .into());
    }
    let plan = record["plan"]
        .as_str()
        .map_or_else(|| ticket::plan_id(reference), str::to_owned);
    let saved = crate::plan::read(root, &plan)?.ok_or_else(|| {
        format!("no plan {plan} yet; record it with `craft plan-create --plan {plan}` first")
    })?;
    let digest = craft_engine::plan::approval(&saved).ok_or_else(|| {
        format!("plan {plan} has no tasks to approve; add them with `craft plan-update`")
    })?;
    let next = implement_step(session, &plan, host);
    // The user's answer the host showed already approved the plan as it stands: an agent's
    // command does not replace it with its report. The agent's run is consumed all the same,
    // so it never labels a later approval.
    if record["approved"]["digest"] == digest.as_str()
        && ticket::approval_source(&record["approved"]) == ticket::HOST_OBSERVED
    {
        if let Some(fields) = record.as_object_mut()
            && fields.remove(AGENT_APPROVAL).is_some()
        {
            state::write(&file, &record, RECORD_BYTES, false)?;
        }
        return Ok(
            json!({"ticket": reference, "plan": plan, "approved": record["approved"], "next": next}),
        );
    }
    let source = ticket::command_source(
        record.get(AGENT_APPROVAL).is_some(),
        record[HOOKS_SEEN] == true,
    );
    if let Some(fields) = record.as_object_mut() {
        fields.remove(AGENT_APPROVAL);
    }
    record["plan"] = json!(plan);
    record["approved"] = json!({"revision": saved["revision"], "digest": digest,
        "source": source, "at": crate::telemetry::now_ms()});
    state::write(&file, &record, RECORD_BYTES, false)?;
    Ok(json!({"ticket": reference, "plan": plan, "approved": record["approved"], "next": next}))
}

/// Set on the session's ticket record once one of its hooks saw a tool call: from then on an
/// approval no agent shell command recorded is the user's own run.
const HOOKS_SEEN: &str = "hooksSeen";
/// When the session's hook saw an agent shell command record a plan approval; the approval
/// it records takes it as its source.
const AGENT_APPROVAL: &str = "agentApproval";

/// Before one of the session's tool calls runs: what its hook sees of who approves the plan
/// of a ticket delivered plan first. A session without such a ticket keeps no record.
pub(crate) fn tool_seen(
    root: &Path,
    session: &str,
    host: &str,
    command: Option<&str>,
) -> Result<(), Failure> {
    // The agent records the user's delivery choice: the step it is told next depends on
    // whether this session's hooks run, so the record keeps that they do.
    let accepting = command.is_some_and(ticket::accept_command);
    // A session with no state yet has no ticket record.
    let Ok(file) = record_file(root, session, accepting) else {
        return Ok(());
    };
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record["delivery"] != "plan" {
        if !accepting || record[HOOKS_SEEN] == true {
            return Ok(());
        }
        if record.is_null() {
            record = json!({"formatVersion": 1});
        }
        record[HOOKS_SEEN] = json!(true);
        if crate::hook::host_path(host, "approval").is_some() {
            record[ANSWERS_SEEN] = json!(true);
        }
        return Ok(state::write(&file, &record, RECORD_BYTES, false)?);
    }
    let agent = command.is_some_and(ticket::approval_command);
    if record[HOOKS_SEEN] == true && !agent {
        return Ok(());
    }
    record[HOOKS_SEEN] = json!(true);
    if agent {
        record[AGENT_APPROVAL] = json!(crate::telemetry::now_ms());
    }
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// After the host's own approval question ran: the user's answer approving the revision of
/// the session's ticket plan it named is recorded as observed by the host. An answer for a
/// revision the plan has moved past, another answer or another plan records nothing.
pub(crate) fn answered(root: &Path, session: &str, answers: &Value) -> Result<(), Failure> {
    let Ok(file) = record_file(root, session, false) else {
        return Ok(());
    };
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    let Some(plan) = record["plan"]
        .as_str()
        .filter(|_| record["delivery"] == "plan")
    else {
        return Ok(());
    };
    let Some(revision) = ticket::observed_approval(answers, plan) else {
        return Ok(());
    };
    let Some(saved) = crate::plan::read(root, plan)? else {
        return Ok(());
    };
    let digest = craft_engine::plan::approval(&saved);
    let Some(digest) = digest.filter(|_| saved["revision"].as_u64() == Some(revision)) else {
        return Ok(());
    };
    record["approved"] = json!({"revision": revision, "digest": digest,
        "source": ticket::HOST_OBSERVED, "at": crate::telemetry::now_ms()});
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}

/// The session's approval of plan `plan` as views show it, with who gave it; `None` when the
/// session approved no such plan or its record cannot be read.
pub(crate) fn approval(root: &Path, session: &str, plan: &Value) -> Option<Value> {
    let file = record_file(root, session, false).ok()?;
    let record = read_record(&file, RECORD_BYTES).ok()?;
    if record["delivery"] != "plan" || record["plan"] != plan["id"] {
        return None;
    }
    let current = craft_engine::plan::approval(plan);
    ticket::approval_view(&record["approved"], current.as_deref())
}

/// How plan `plan`, as it stands, was carried out in the session because no one could answer:
/// its revision and what said so. `None` otherwise, also when the plan changed since.
pub(crate) fn proceeded(root: &Path, session: &str, plan: &Value) -> Option<Value> {
    let file = record_file(root, session, false).ok()?;
    let record = read_record(&file, RECORD_BYTES).ok()?;
    let carried = &record[PROCEEDED];
    let current = craft_engine::plan::approval(plan)?;
    (record["delivery"] == "plan"
        && record["plan"] == plan["id"]
        && carried["digest"].as_str() == Some(&current))
    .then(|| json!({"revision": carried["revision"], "source": carried["source"]}))
}

/// Why file edits wait in this session and the step that lets them through.
pub(crate) struct Due {
    pub why: String,
    pub next: String,
}

/// Why file edits wait in this session, with the step that lets them through: its ticket was
/// planned and the plan is missing, has no tasks, or changed since the user approved it.
/// `None` when nothing waits, including when the record or plan cannot be read.
pub(crate) fn approval_due(root: &Path, session: &str, host: &str) -> Option<String> {
    let Due { why, next } = awaiting(root, session, host)?;
    Some(format!("Craft holds file edits: {why}. {next}"))
}

/// The plan approval the session waits for, `None` when nothing waits.
pub(crate) fn awaiting(root: &Path, session: &str, host: &str) -> Option<Due> {
    let file = record_file(root, session, false).ok()?;
    let record = read_record(&file, RECORD_BYTES).ok()?;
    if record["delivery"] != "plan" || record["plan"].is_null() {
        return None;
    }
    let reference = record["ticket"].as_str()?;
    let plan = record["plan"].as_str()?;
    let saved = crate::plan::read(root, plan).ok()?;
    let current = saved.as_ref().and_then(craft_engine::plan::approval);
    // Carried out where no one could approve it: nothing waits for an approval.
    if current.is_some() && record[PROCEEDED]["digest"].as_str() == current.as_deref() {
        return None;
    }
    let approved = record["approved"]["digest"].as_str();
    let why = match (&saved, &current, approved) {
        (_, Some(current), Some(approved)) if current == approved => return None,
        (None, _, _) => {
            format!("the user chose to plan {reference} first and plan {plan} is not recorded yet")
        }
        (Some(_), None, _) => format!("plan {plan} for {reference} has no tasks yet"),
        (Some(_), Some(_), None) => {
            format!("the user has not approved plan {plan} for {reference} yet")
        }
        (Some(_), Some(_), Some(_)) => format!(
            "plan {plan} for {reference} changed since {}",
            ticket::approved_by(ticket::approval_source(&record["approved"]))
        ),
    };
    let observed = observed_approval_tool(host, &record);
    let revision = saved.as_ref().and_then(|s| s["revision"].as_u64());
    let next = format!(
        "Record the plan's tasks, {} Only if the user now chooses to implement directly, run `craft ticket {} --accept direct --session {session}` instead.",
        approval_step(
            reference,
            session,
            plan,
            revision,
            Some(host),
            observed.as_deref()
        ),
        ticket::selector(reference)
    );
    Some(Due { why, next })
}

/// Whether the session's ticket is delivered by a plan, whether or not its review was offered.
pub(crate) fn plan_first(root: &Path, session: &str) -> bool {
    record_file(root, session, false)
        .and_then(|file| read_record(&file, RECORD_BYTES))
        .is_ok_and(|record| record["delivery"] == "plan")
}

/// Whether the session's work with no ticket is offered its delivery choice now: once per
/// session, never after a ticket's or work's delivery was recorded, and never while
/// `bound` says a task is already bound. The offer, or the reason it is not due, is kept so
/// later prompts and edits read one small record. An event `applies` says is no change
/// leaves the offer for a later one. `again` offers it for other work in the same session.
pub(crate) fn work_offer_due(
    root: &Path,
    session: &str,
    applies: impl FnOnce() -> bool,
    bound: impl FnOnce() -> bool,
    again: bool,
) -> Result<bool, Failure> {
    let file = record_file(root, session, true)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if !again && (record.get("ticket").is_some() || record[WORK_OFFERED] == true) || !applies() {
        return Ok(false);
    }
    let due = !bound();
    if record.is_null() {
        record = json!({"formatVersion": 1});
    }
    record[WORK_OFFERED] = json!(true);
    state::write(&file, &record, RECORD_BYTES, false)?;
    Ok(due)
}

/// Set on the session's ticket record once its work with no ticket was offered a delivery
/// choice, or found already bound to a task.
const WORK_OFFERED: &str = "workOffered";

/// The ticket whose delivery the session recorded, `None` without one.
pub(crate) fn recorded(root: &Path, session: &str) -> Option<String> {
    let file = record_file(root, session, false).ok()?;
    let record = read_record(&file, RECORD_BYTES).ok()?;
    record["ticket"].as_str().map(str::to_owned)
}

/// The ticket whose planned delivery the session accepted and whose review was not yet
/// offered, `None` without one.
pub(crate) fn planned(root: &Path, session: &str) -> Option<String> {
    let file = record_file(root, session, false).ok()?;
    let record = read_record(&file, RECORD_BYTES).ok()?;
    (record["delivery"] == "plan" && record["reviewOffered"] != true && !review::known(&record))
        .then(|| record["ticket"].as_str().map(str::to_owned))
        .flatten()
}

/// The ticket whose review is due: the planned change changed files, at this turn (`changed`)
/// or an earlier one, and the review was not yet offered. A turn whose stop named something
/// else first, such as a check to run, keeps it due for a later turn.
pub(crate) fn review_due(
    root: &Path,
    session: &str,
    changed: bool,
) -> Result<Option<String>, Failure> {
    let Some(ticket) = planned(root, session) else {
        return Ok(None);
    };
    let file = record_file(root, session, false)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    if record["reviewDue"] != true {
        if !changed {
            return Ok(None);
        }
        record["reviewDue"] = json!(true);
        state::write(&file, &record, RECORD_BYTES, false)?;
    }
    Ok(Some(ticket))
}

/// The review was offered to the user: it is not offered again.
pub(crate) fn review_offered(root: &Path, session: &str) -> Result<(), Failure> {
    let file = record_file(root, session, false)?;
    let _lock = locked(&file);
    let mut record = read_record(&file, RECORD_BYTES)?;
    record["reviewOffered"] = json!(true);
    // The user's answer to it settles the pull request too.
    if record[review::OFFER].is_null() {
        record[review::OFFER] = json!({"at": crate::telemetry::now_ms()});
    }
    Ok(state::write(&file, &record, RECORD_BYTES, false)?)
}
