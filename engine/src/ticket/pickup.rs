//! Work picked up from a tracker, recognized by what the agent does and never by the words of
//! a prompt: a tool call that reads one issue, then a command that starts work on a change.
//! A list or search of issues picks nothing.
use super::{issue_id, key, number, url};
use crate::review::{api_writes, walk};
use serde_json::Value;

/// Shell words that open a compound command: `for i in 1 2; do gh issue view $i; done` runs
/// the read after `do`.
const COMPOUND: [&str; 9] = [
    "do", "then", "else", "elif", "if", "while", "until", "{", "!",
];

/// The issues `command` reads one by one, `None` when it reads none. A read whose issue the
/// text does not name (a loop's variable) counts as a read and adds no id.
pub fn reads(command: &str) -> Option<Vec<String>> {
    let mut found = false;
    let mut ids: Vec<String> = Vec::new();
    walk(command, &mut |words| {
        if let Some(id) = read(simple(words)) {
            found = true;
            if let Some(id) = id
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        false
    });
    found.then_some(ids)
}

/// The command a segment runs: compound openers, assignments, wrapper words and the runners
/// `timeout`, `nice` and `sudo` with their options removed.
pub(super) fn simple(words: &[String]) -> &[String] {
    let mut rest = crate::safety::command(words);
    while let Some((first, after)) = rest.split_first() {
        let name = first.rsplit('/').next().unwrap_or(first);
        rest = if COMPOUND.contains(&name) {
            after
        } else if matches!(name, "timeout" | "gtimeout" | "nice" | "sudo") {
            let options = after
                .iter()
                .position(|word| {
                    !word.starts_with('-') && !word.starts_with(|c: char| c.is_ascii_digit())
                })
                .unwrap_or(after.len());
            &after[options..]
        } else {
            return rest;
        };
        rest = crate::safety::command(rest);
    }
    rest
}

/// Whether one command reads a single issue, with its id when the words name it.
fn read(words: &[String]) -> Option<Option<String>> {
    let (executable, args) = words.split_first()?;
    let executable = executable.rsplit('/').next().unwrap_or(executable);
    let executable = executable.strip_suffix(".exe").unwrap_or(executable);
    let has = |sequence: &[&str]| {
        args.windows(sequence.len())
            .any(|at| at.iter().zip(sequence).all(|(word, want)| word == want))
    };
    let named = || args.iter().find_map(|word| named_issue(word));
    match executable {
        "gh" | "glab" if has(&["issue", "view"]) || has(&["issue", "develop"]) => Some(named()),
        "gh" | "glab" if args.iter().any(|word| word == "api") && !api_writes(args) => {
            if let Some(id) = args.iter().find_map(|word| api_issue(word)) {
                return Some(id);
            }
            // The configured GitHub Project read asks GraphQL for one issue by its number.
            args.iter()
                .any(|word| word.contains("issue(number"))
                .then(|| {
                    args.iter()
                        .find_map(|word| word.strip_prefix("number=").and_then(issue_id))
                })
        }
        "acli" if has(&["workitem", "view"]) => Some(named()),
        "jira" if has(&["issue", "view"]) => Some(named()),
        "az" if has(&["work-item", "show"]) => Some(named()),
        _ => None,
    }
}

/// The issue a word names: a number, `#12`, a tracker key or an issue URL.
fn named_issue(word: &str) -> Option<String> {
    let bare = word.strip_prefix('#').unwrap_or(word);
    (number(bare) || key(bare) || url(word))
        .then(|| issue_id(word))
        .flatten()
}

/// Whether an API path reads one issue (`repos/o/r/issues/12`), with its id unless it is a
/// variable. `issues?state=open` lists issues and `issues/12/comments` is also a pull
/// request's, so neither is one.
fn api_issue(word: &str) -> Option<Option<String>> {
    let path = word.split('?').next().unwrap_or_default();
    let (before, id) = path.trim_end_matches('/').rsplit_once("/issues/")?;
    (!before.is_empty() && !id.is_empty() && !id.contains('/')).then(|| named_issue(id))
}

/// The issue a tracker's MCP tool reads, `None` for any other tool: GitHub `issue_read` and
/// `get_issue`, GitLab `get_issue`, Atlassian `getJiraIssue`, `jira_get_issue`, Azure
/// `get_work_item`. Hosts put the server's name before the tool's. An id the call does not
/// name is empty.
pub fn tool_read(tool: &str, input: &Value) -> Option<String> {
    const READS: [&str; 5] = [
        "issueread",
        "getissue",
        "getjiraissue",
        "getworkitem",
        "readissue",
    ];
    let name: String = tool
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !READS.iter().any(|read| name.ends_with(read)) {
        return None;
    }
    let id = [
        "issue_number",
        "issueIdOrKey",
        "issue_key",
        "issue_iid",
        "issue_id",
        "issueNumber",
        "number",
        "key",
        "id",
    ]
    .iter()
    .find_map(|field| match &input[*field] {
        Value::Number(id) => Some(id.to_string()),
        Value::String(id) => named_issue(id),
        _ => None,
    });
    Some(id.unwrap_or_default())
}

/// Whether `git <subcommand> <rest>` starts work on a change: a new branch, or a worktree for
/// one. A detached worktree, or one at a commit or branch that exists, is a copy to read or
/// review, not work.
pub fn starts_work(subcommand: &str, rest: &[&str]) -> bool {
    let short = |flags: &str| {
        rest.iter().any(|word| {
            word.strip_prefix('-').is_some_and(|group| {
                !group.starts_with('-') && group.contains(|c| flags.contains(c))
            })
        })
    };
    let long = |names: &[&str]| {
        rest.iter()
            .any(|word| names.contains(&word.split('=').next().unwrap_or(word)))
    };
    match subcommand {
        "switch" => short("cC") || long(&["--create", "--force-create", "--orphan"]),
        "checkout" => short("bB") || long(&["--orphan"]),
        "branch" => rest.first().is_some_and(|word| !word.starts_with('-')),
        "worktree" if rest.first() == Some(&"add") => {
            let places = rest[1..].iter().filter(|word| !word.starts_with('-'));
            // Without a commit Git makes a branch named after the folder.
            short("bB") || !short("d") && !long(&["--detach"]) && places.count() == 1
        }
        _ => false,
    }
}

/// The subcommand `git` runs with `args`: the first word that is no option or option's value.
fn subcommand(args: &[String]) -> Option<&str> {
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        match word {
            "-C" | "-c" | "--git-dir" | "--work-tree" => drop(words.next()),
            option if option.starts_with('-') => {}
            word => return Some(word),
        }
    }
    None
}

/// Whether `command` runs a program whose writes its text does not name: an interpreter, a
/// patch or a formatter.
pub fn writes_unseen(command: &str) -> bool {
    const PROGRAMS: [&str; 8] = [
        "python", "python3", "node", "ruby", "perl", "deno", "bun", "patch",
    ];
    const SHELLS: [&str; 3] = ["sh", "bash", "zsh"];
    let mut found = false;
    walk(command, &mut |words| {
        let words = simple(words);
        let Some((executable, args)) = words.split_first() else {
            return false;
        };
        let name = executable.rsplit('/').next().unwrap_or(executable);
        found = PROGRAMS.contains(&name)
            // A shell given a script file; the commands of `-c` are read on their own.
            || SHELLS.contains(&name) && args.first().is_some_and(|word| !word.starts_with('-'))
            || name == "git" && matches!(subcommand(args), Some("apply" | "am"));
        found
    });
    found
}

/// The delivery a user chose in the host's own question.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Choice {
    Plan,
    Direct,
    /// An answer in the user's own words, which the agent reads.
    Other,
}

impl Choice {
    pub fn name(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Direct => "direct",
            Self::Other => "other",
        }
    }
}

/// The options of the delivery question. Their leading numbers stay when the agent asks in
/// the user's language, so the answer is read by number, not by words.
pub const PLAN_FIRST: &str = "1. Plan first";
pub const DIRECT: &str = "2. Implement directly";

/// The number an option starts with: `1. Plan first`, `2) Directly`.
pub fn option_number(label: &str) -> Option<u32> {
    let label = label.trim_start();
    let digits = label.len() - label.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let marked = label[digits..].starts_with(['.', ')', ':']);
    (digits > 0 && marked)
        .then(|| label[..digits].parse().ok())
        .flatten()
}

/// The mark the delivery question about `reference` ends with, so it is known in any language
/// and no other question is taken for it.
pub fn delivery_mark(reference: &str) -> String {
    let id = issue_id(reference);
    let name = super::work_name(reference)
        .or(id.as_deref())
        .unwrap_or(reference);
    format!("[deliver {name}]")
}

/// The option labels of one question a hook saw, when they are numbered `1.` and `2.`.
pub(super) fn numbered(pair: &Value) -> Option<Vec<&str>> {
    let options: Vec<&str> = pair["options"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    [1, 2]
        .iter()
        .all(|n| options.iter().any(|o| option_number(o) == Some(*n)))
        .then_some(options)
}

/// The user's answer to the delivery question about `reference` among the
/// `[{question, answer, options}]` a hook saw: a question with numbered options that carries
/// its [`delivery_mark`], or one that offers both of Craft's English options.
pub fn observed_choice(answers: &Value, reference: &str) -> Option<Choice> {
    let mark = delivery_mark(reference);
    let english = |label: &str| {
        let words = label
            .trim_start_matches(|c: char| c.is_ascii_digit() || ".): ".contains(c))
            .trim_end_matches(" (Recommended)");
        match words {
            "Plan first" => Some(Choice::Plan),
            "Implement directly" => Some(Choice::Direct),
            _ => None,
        }
    };
    answers.as_array()?.iter().find_map(|pair| {
        let answer = pair["answer"].as_str()?;
        if pair["question"].as_str()?.contains(&mark)
            && let Some(options) = numbered(pair)
        {
            return Some(
                match option_number(answer).filter(|_| options.contains(&answer)) {
                    Some(1) => Choice::Plan,
                    Some(2) => Choice::Direct,
                    _ => Choice::Other,
                },
            );
        }
        let offered: Vec<Choice> = pair["options"]
            .as_array()?
            .iter()
            .filter_map(|option| english(option.as_str()?))
            .collect();
        (offered.contains(&Choice::Plan) && offered.contains(&Choice::Direct))
            .then(|| english(answer).unwrap_or(Choice::Other))
    })
}

/// The issues `command` reads with the project's own read, given as the `executable` and
/// `args` it takes for the issue `marker`: the words before the issue must match.
pub fn configured_reads(
    command: &str,
    executable: &str,
    args: &[String],
    marker: &str,
) -> Option<Vec<String>> {
    let at = args.iter().position(|arg| arg.contains(marker))?;
    let (before, after) = args[at].split_once(marker)?;
    let mut found = None;
    walk(command, &mut |words| {
        let Some((name, given)) = simple(words).split_first() else {
            return false;
        };
        if name.rsplit('/').next() != executable.rsplit('/').next()
            || given.len() <= at
            || given[..at] != args[..at]
        {
            return false;
        }
        if let Some(id) = given[at]
            .strip_prefix(before)
            .and_then(|rest| rest.strip_suffix(after))
        {
            let ids: &mut Vec<String> = found.get_or_insert_default();
            ids.extend(named_issue(id));
        }
        false
    });
    found
}

/// Whether `path` is a document: written about an issue as often as for it, so it waits for
/// no delivery choice until it is committed or gets a branch.
pub fn document(path: &str) -> bool {
    [".md", ".mdx", ".txt", ".rst", ".adoc"]
        .iter()
        .any(|extension| path.to_ascii_lowercase().ends_with(extension))
}

#[cfg(test)]
mod tests;
