//! Whether a configured code host or tracker can be read: one parameter-free read per binding,
//! and what its exit status and error text mean, as a stable outcome code and a fix. Nothing
//! here runs the read; the fix never repeats what the command printed beyond a redacted line.
use super::setups;
use serde_json::{Value, json};

/// How long one check read may take.
pub const TIMEOUT_SECONDS: u64 = 15;

/// The services a check reads; Git is local and needs no login.
const SERVICES: [&str; 2] = ["codehost", "tasks"];

/// Outcome codes, stable for scripts and docs.
pub const CODES: [&str; 8] = [
    "ok",
    "command-missing",
    "not-logged-in",
    "access-denied",
    "not-found",
    "timeout",
    "failed",
    "not-checked",
];

fn not_checked(entry: &mut Value, reason: &str) {
    entry["code"] = json!("not-checked");
    entry["reason"] = json!(reason);
}

fn cli(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

/// The read that needs no parameter for one expanded binding: the repository, Project or Jira
/// site the binding names, as the signed-in account sees it.
fn read(binding: &Value) -> Option<(Vec<String>, String)> {
    let setup = binding["setup"].as_str();
    match (binding["provider"].as_str()?, setup) {
        ("github", Some("github-project")) => {
            let project = &binding["project"];
            let number = setups::project_number(project);
            let owner = project["owner"].as_str()?.to_string();
            let target = format!("Project {owner}/{number}");
            let mut args = cli(&["project", "view"]);
            args.extend([
                number,
                "--owner".into(),
                owner,
                "--format".into(),
                "json".into(),
            ]);
            Some((args, target))
        }
        ("github", _) => {
            binding["repository"].as_str()?;
            let repository = setups::github_repo(binding);
            let mut args = cli(&["repo", "view"]);
            args.extend([repository.clone(), "--json".into(), "name".into()]);
            Some((args, repository))
        }
        ("gitlab", _) => {
            binding["repository"].as_str()?;
            let repository = setups::gitlab_repo(binding);
            let mut args = cli(&["repo", "view"]);
            args.extend([repository.clone(), "--output".into(), "json".into()]);
            Some((args, repository))
        }
        ("jira", Some("jira")) => {
            let target = binding["site"]
                .as_str()
                .map_or("Jira".to_string(), |site| format!("Jira {site}"));
            Some((
                cli(&["jira", "project", "list", "--limit", "1", "--json"]),
                target,
            ))
        }
        _ => None,
    }
}

/// One check per configured code host or tracker binding: a command and its arguments, or
/// `not-checked` with the reason. A service without a binding is not listed.
pub fn plan(settings: &Value) -> Vec<Value> {
    SERVICES
        .iter()
        .filter_map(|service| {
            let binding = setups::expand(settings.pointer(&format!("/services/{service}"))?);
            let mut entry = json!({
                "service": service,
                "provider": binding["provider"],
                "transport": binding["transport"],
            });
            if let Some(setup) = binding.get("setup") {
                entry["setup"] = setup.clone();
            }
            if binding["transport"] == "mcp" {
                not_checked(
                    &mut entry,
                    "an MCP binding is read through the host's MCP connection, which craft cannot open: ask the agent to read one item",
                );
                return Some(entry);
            }
            let Some(command) = binding["command"].as_str() else {
                not_checked(&mut entry, "the binding names no command");
                return Some(entry);
            };
            let Some((args, target)) = read(&binding) else {
                not_checked(
                    &mut entry,
                    "no read without parameters is known for this binding: run one of its read operations to check it",
                );
                return Some(entry);
            };
            entry["command"] = json!(command);
            entry["args"] = json!(args);
            entry["target"] = json!(target);
            entry["host"] = binding["host"].clone();
            entry["timeoutSeconds"] = json!(TIMEOUT_SECONDS);
            Some(entry)
        })
        .collect()
}

fn any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

/// A token, password or credential-bearing URL in one word, replaced.
fn redact_word(word: &str) -> String {
    const PREFIXES: [&str; 8] = [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "ATATT",
    ];
    if PREFIXES.iter().any(|prefix| word.contains(prefix)) {
        return "[redacted]".into();
    }
    if let Some((scheme, rest)) = word.split_once("://")
        && let Some((userinfo, host)) = rest.split_once('@')
        && !userinfo.contains('/')
    {
        return format!("{scheme}://[redacted]@{host}");
    }
    let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let tokenish = bare.len() >= 24
        && bare
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_+/=.".contains(&b))
        && bare.bytes().any(|b| b.is_ascii_digit())
        && bare.bytes().any(|b| b.is_ascii_alphabetic())
        && !bare.contains('.');
    if tokenish {
        "[redacted]".into()
    } else {
        word.into()
    }
}

/// The first line the command printed, with credentials removed and at most 200 characters.
pub fn redacted_line(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let line: Vec<String> = line.split_whitespace().map(redact_word).collect();
    let line = line.join(" ");
    Some(match line.char_indices().nth(200) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    })
}

fn login_fix(command: &str, host: Option<&str>) -> String {
    let hostname = host.map_or(String::new(), |host| format!(" --hostname {host}"));
    match command {
        "gh" => format!("Run `gh auth login{hostname}`, or set GH_TOKEN for this shell"),
        "glab" => format!("Run `glab auth login{hostname}`, or set GITLAB_TOKEN for this shell"),
        "acli" => "Run `acli jira auth login`".into(),
        other => format!("Sign {other} in to the service, then run `craft doctor` again"),
    }
}

fn install_fix(command: &str) -> String {
    match command {
        "gh" => "Install the GitHub CLI (https://cli.github.com) or set the binding's command to its path".into(),
        "glab" => "Install the GitLab CLI (https://gitlab.com/gitlab-org/cli) or set the binding's command to its path".into(),
        "acli" => "Install the Atlassian CLI (https://developer.atlassian.com/cloud/acli) or set the binding's command to its path".into(),
        other => format!("Install {other} or set the binding's command to its path"),
    }
}

/// What a check read's run means. `ran` holds `started`, `exit` (null when it did not end on
/// its own), `timedOut`, `output` and, when it did not start, `error`.
pub fn outcome(check: &Value, ran: &Value) -> Value {
    let command = check["command"].as_str().unwrap_or("the command");
    // The provider's CLI, whatever path or wrapper the binding runs it by.
    let base = match check["provider"].as_str() {
        Some("github") => "gh",
        Some("gitlab") => "glab",
        Some("jira") => "acli",
        _ => std::path::Path::new(command)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(command),
    };
    let target = check["target"].as_str().unwrap_or("the service");
    let host = check["host"].as_str();
    let output = ran["output"].as_str().unwrap_or_default();
    let text = output.to_lowercase();
    let line = redacted_line(output);
    let project = check["setup"] == "github-project";
    let (code, detail, fix) = if ran["started"] == false {
        let error = ran["error"].as_str().unwrap_or_default().to_lowercase();
        if any(
            &error,
            &["not found", "no such file", "os error 2", "cannot find"],
        ) {
            (
                "command-missing",
                format!("{command} is not installed or not on PATH"),
                Some(install_fix(base)),
            )
        } else {
            (
                "failed",
                format!("{command} could not be started"),
                Some(format!(
                    "Check that {command} can run from this shell, then run `craft doctor` again"
                )),
            )
        }
    } else if ran["timedOut"] == true {
        (
            "timeout",
            format!("reading {target} did not finish in {TIMEOUT_SECONDS}s"),
            Some(
                "Check the network, proxy or VPN to the service, then run `craft doctor` again"
                    .into(),
            ),
        )
    } else if ran["exit"] == 0 {
        ("ok", format!("{command} reads {target}"), None)
    } else if any(
        &text,
        &[
            "auth login",
            "not logged in",
            "not logged into",
            "bad credentials",
            "unauthorized",
            "unauthenticated",
            "not authenticated",
            "no token",
            "token is expired",
            "token has expired",
            "authentication required",
        ],
    ) {
        (
            "not-logged-in",
            format!("{command} is not signed in to read {target}"),
            Some(login_fix(base, host)),
        )
    } else if any(
        &text,
        &[
            "forbidden",
            "missing required scope",
            "required scopes",
            "insufficient",
            "not accessible",
            "access denied",
            "permission",
            "not authorized",
        ],
    ) {
        let fix = if project && base == "gh" {
            "Run `gh auth refresh -s read:project` so the token may read Projects, or ask for access to the Project".to_string()
        } else {
            format!("Ask for read access to {target}, or sign in as an account that has it")
        };
        (
            "access-denied",
            format!("the signed-in account may not read {target}"),
            Some(fix),
        )
    } else if any(
        &text,
        &[
            "not found",
            "could not resolve to",
            "does not exist",
            "no such",
        ],
    ) {
        (
            "not-found",
            format!("{target} was not found as the signed-in account sees it"),
            Some(format!(
                "Check the binding's {} in .craft/project.json, or whether this account can see it (private ones read as missing)",
                if project {
                    "project owner and number"
                } else {
                    "repository"
                }
            )),
        )
    } else {
        let exit = ran["exit"]
            .as_i64()
            .map_or("no exit code".into(), |code| format!("exit {code}"));
        let shown: Vec<&str> = check["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        (
            "failed",
            format!("reading {target} failed ({exit})"),
            Some(format!("Run `{command} {}` to see why", shown.join(" "))),
        )
    };
    let mut result = json!({
        "code": code,
        "status": if code == "ok" { "ok" } else { "problem" },
        "detail": detail,
    });
    if let Some(fix) = fix {
        result["fix"] = json!(fix);
    }
    if code != "ok"
        && let Some(line) = line
    {
        result["said"] = json!(line);
    }
    result
}

#[cfg(test)]
mod tests;
