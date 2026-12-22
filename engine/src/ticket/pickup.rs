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

/// The command a segment runs: compound openers, assignments and wrapper words removed.
fn simple(words: &[String]) -> &[String] {
    let mut rest = crate::safety::command(words);
    while rest
        .first()
        .is_some_and(|word| COMPOUND.contains(&word.as_str()))
    {
        rest = crate::safety::command(&rest[1..]);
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
        "gh" | "glab" if has(&["issue", "view"]) => Some(named()),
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
/// one. A detached worktree is a copy to compare with, not work.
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
        "worktree" => rest.first() == Some(&"add") && !short("d") && !long(&["--detach"]),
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

/// The user's answer to the delivery question about `reference` among the
/// `[{question, answer, options}]` a hook saw. A question is that one when its options are
/// numbered `1.` and `2.` and it names the work, or when an option is Craft's own English one.
pub fn observed_choice(answers: &Value, reference: &str) -> Option<Choice> {
    let id = issue_id(reference);
    let name = super::work_name(reference)
        .or(id.as_deref())
        .unwrap_or(reference);
    let english = |label: &str| {
        let words = label
            .trim_start_matches(|c: char| c.is_ascii_digit() || ".): ".contains(c))
            .to_ascii_lowercase();
        if words.starts_with("implement directly") {
            Some(Choice::Direct)
        } else if words.starts_with("plan first") {
            Some(Choice::Plan)
        } else {
            None
        }
    };
    answers.as_array()?.iter().find_map(|pair| {
        let options: Vec<&str> = pair["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let numbered = [1, 2]
            .iter()
            .all(|n| options.iter().any(|o| option_number(o) == Some(*n)))
            && mentions(pair["question"].as_str()?, name);
        if !numbered && !options.iter().any(|label| english(label).is_some()) {
            return None;
        }
        let answer = pair["answer"].as_str()?;
        if !options.contains(&answer) {
            return Some(Choice::Other);
        }
        Some(
            english(answer).unwrap_or(match option_number(answer).filter(|_| numbered) {
                Some(1) => Choice::Plan,
                Some(2) => Choice::Direct,
                _ => Choice::Other,
            }),
        )
    })
}

/// Whether `text` names `name` as a word of its own: `371` in `#371`, not in `1371`.
pub fn mentions(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric();
    !name.is_empty()
        && text.match_indices(name).any(|(at, found)| {
            !text[..at].ends_with(word) && !text[at + found.len()..].starts_with(word)
        })
}

#[cfg(test)]
mod tests;
