//! The pull request a delivery ends with, recognized by the call that opens it and never by
//! the words of a prompt: it is offered an independent review first.
use super::pickup::{numbered, option_number, simple};
use crate::review::{api_writes, walk};
use serde_json::Value;

/// The options of the review question, in Craft's words; an agent may translate the words
/// and keeps the numbers.
pub const REVIEW: &str = "1. Review first";
pub const OPEN: &str = "2. Open it now";

/// Whether pull requests are offered a review: unless `routing.reviewOffer` is false.
pub fn enabled(settings: &Value) -> bool {
    settings["routing"]["reviewOffer"] != false
}

/// A pull request a call opens, with the branches it names.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Opened {
    pub head: Option<String>,
    pub base: Option<String>,
}

/// The pull or merge request `command` opens, `None` when it opens none.
pub fn opened(command: &str) -> Option<Opened> {
    let mut found = None;
    walk(command, &mut |words| {
        let words: Vec<&str> = simple(words).iter().map(String::as_str).collect();
        if let Some((program, args)) = words.split_first() {
            found = found.take().or_else(|| opens(program, args));
        }
        found.is_some()
    });
    found
}

/// The program's name without its folder.
fn name(program: &str) -> &str {
    let program = program.rsplit(['/', '\\']).next().unwrap_or(program);
    program.strip_suffix(".exe").unwrap_or(program)
}

fn opens(program: &str, args: &[&str]) -> Option<Opened> {
    if args
        .iter()
        .any(|word| matches!(*word, "--help" | "--dry-run"))
        || args.last() == Some(&"-h")
    {
        return None;
    }
    let has = |sequence: &[&str]| args.windows(sequence.len()).any(|at| at == sequence);
    let (head, base): (&[&str], &[&str]) = match name(program) {
        "gh" if has(&["pr", "create"]) || has(&["pr", "new"]) => {
            (&["--head", "-H"], &["--base", "-B"])
        }
        "glab" if has(&["mr", "create"]) || has(&["mr", "new"]) => {
            (&["--source-branch", "-s"], &["--target-branch", "-b"])
        }
        "az" if has(&["repos", "pr", "create"]) => {
            (&["--source-branch", "-s"], &["--target-branch", "-t"])
        }
        "gh" | "glab" if args.contains(&"api") && opens_by_api(args) => (&[], &[]),
        "az" if opens_by_az(args) => (&[], &[]),
        "git"
            if args.contains(&"push")
                && args
                    .iter()
                    .any(|word| word.contains("merge_request.create")) =>
        {
            (&[], &[])
        }
        _ => return None,
    };
    let field = |names: &[&str]| {
        args.iter().find_map(|word| {
            let (name, value) = word.split_once('=')?;
            names.contains(&name).then(|| branch(value)).flatten()
        })
    };
    let option = |names: &[&str]| {
        args.windows(2)
            .find(|at| names.contains(&at[0]))
            .and_then(|at| branch(at[1]))
            .or_else(|| field(names))
            .or_else(|| {
                // `-Hfix/x`: a short option with its value attached.
                let short = names.iter().find(|name| !name.starts_with("--"))?;
                args.iter()
                    .filter(|word| !word.starts_with("--"))
                    .find_map(|word| word.strip_prefix(short))
                    .and_then(branch)
            })
    };
    Some(Opened {
        head: option(head).or_else(|| field(&["head", "source_branch"])),
        base: option(base).or_else(|| field(&["base", "target_branch"])),
    })
}

/// Whether an API call creates a pull request: a write to the collection itself, not to one
/// request or its comments, or the GraphQL mutation.
fn opens_by_api(args: &[&str]) -> bool {
    let owned: Vec<String> = args.iter().map(|word| (*word).to_owned()).collect();
    let collection = args.iter().any(|word| {
        let path = word.split('?').next().unwrap_or_default();
        let path = path.trim_end_matches('/');
        path.ends_with("/pulls") || path.ends_with("/merge_requests")
    });
    collection && api_writes(&owned) || args.iter().any(|word| word.contains("createPullRequest"))
}

/// The same through Azure's generic calls: `az rest` and `az devops invoke`.
fn opens_by_az(args: &[&str]) -> bool {
    let value = |names: &[&str]| {
        args.windows(2)
            .find(|at| names.contains(&at[0]))
            .map(|at| at[1].to_ascii_lowercase())
            .unwrap_or_default()
    };
    if args.first() == Some(&"rest") {
        let uri = value(&["--uri", "--url", "-u"]);
        let path = uri.split('?').next().unwrap_or_default();
        return value(&["--method", "-m"]) == "post"
            && path.trim_end_matches('/').ends_with("/pullrequests");
    }
    args.starts_with(&["devops", "invoke"])
        && value(&["--http-method"]) == "post"
        && value(&["--resource"]) == "pullrequests"
}

/// A branch as Git names it: without an owner (`me:fix/x`) or the `refs/heads/` prefix; a
/// variable, or a word Git would read as an option, names none.
fn branch(word: &str) -> Option<String> {
    let word = word.rsplit_once(':').map_or(word, |(_, branch)| branch);
    let word = word.strip_prefix("refs/heads/").unwrap_or(word);
    (!word.is_empty() && !word.starts_with('-') && !word.contains(['$', '`'])).then(|| word.into())
}

/// The pull or merge request an MCP tool call opens: GitHub `create_pull_request`, GitLab
/// `create_merge_request`, Azure `repo_create_pull_request`. Hosts put the server's name
/// before the tool's.
pub fn tool_opened(tool: &str, input: &Value) -> Option<Opened> {
    let name: String = tool
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !["createpullrequest", "createmergerequest"]
        .iter()
        .any(|create| name.ends_with(create))
    {
        return None;
    }
    let field = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| input[*name].as_str().and_then(branch))
    };
    Some(Opened {
        head: field(&["head", "source_branch", "sourceRefName", "sourceBranch"]),
        base: field(&["base", "target_branch", "targetRefName", "targetBranch"]),
    })
}

/// The repository an MCP tool call names, by its last name; `None` when it names none.
pub fn tool_repository(input: &Value) -> Option<&str> {
    let named = input["repo"]
        .as_str()
        .or_else(|| input["repository"].as_str())?;
    named.trim_end_matches('/').rsplit('/').next()
}

/// The mark the review question about `branch` ends with, so it is known in any language and
/// no other question is taken for it.
pub fn mark(branch: &str) -> String {
    format!("[review {branch}]")
}

/// What the user chose in the review question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Review,
    Open,
}

/// The user's answer to the review question about `branch` among the
/// `[{question, answer, options}]` a hook saw: one that carries its [`mark`], answered with
/// one of its numbered options. An answer in the user's own words is no choice Craft reads.
pub fn observed_choice(answers: &Value, branch: &str) -> Option<Choice> {
    let mark = mark(branch);
    answers.as_array()?.iter().find_map(|pair| {
        let answer = pair["answer"].as_str()?;
        let options = numbered(pair)?;
        if !pair["question"].as_str()?.contains(&mark) || !options.contains(&answer) {
            return None;
        }
        match option_number(answer) {
            Some(1) => Some(Choice::Review),
            Some(2) => Some(Choice::Open),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests;
