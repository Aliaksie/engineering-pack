//! What a `git commit` takes of files staged and then changed again. A check reads the working
//! tree and a commit takes the index, so such a file reaches the commit with content no check
//! read, unless the same command stages it first.
use serde_json::{Value, json};
use std::cell::RefCell;

/// What one `git add` or `git commit` call puts into the index, or commits, from the working
/// tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Takes {
    Nothing,
    /// Every file, untracked ones too.
    All,
    /// Every file the index holds.
    Tracked,
    /// The files these pathspecs name.
    Paths(Vec<String>),
    /// Only the files these pathspecs name, and nothing else that is staged.
    Only(Vec<String>),
}

/// A `git add` or `git commit` call: whether it commits, and what it takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub commits: bool,
    pub takes: Takes,
}

/// Collects the calls [`crate::standards::git_directories`] offers, in its order.
#[derive(Default)]
pub struct Calls(RefCell<Vec<Call>>);

impl Calls {
    /// Whether the call is a `git add` or a `git commit`; keeps it when it is.
    pub fn wanted(&self, subcommand: &str, words: &[&str]) -> bool {
        let call = match subcommand {
            "commit" => Call {
                commits: true,
                takes: commit(words),
            },
            "add" | "stage" => Call {
                commits: false,
                takes: add(words),
            },
            _ => return false,
        };
        self.0.borrow_mut().push(call);
        true
    }

    pub fn into_vec(self) -> Vec<Call> {
        self.0.into_inner()
    }
}

/// `words` without shell redirections, which name no argument of the command.
fn arguments<'a>(words: &[&'a str]) -> Vec<&'a str> {
    let mut kept = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let bare = word.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
        if bare.starts_with(['<', '>']) {
            if bare.trim_matches(['<', '>', '|']).is_empty() {
                words.next();
            }
            continue;
        }
        kept.push(*word);
    }
    kept
}

/// A pathspec without the quotes around it.
fn plain(word: &str) -> String {
    let inner = ['"', '\''].iter().find_map(|quote| {
        word.strip_prefix(*quote)
            .and_then(|rest| rest.strip_suffix(*quote))
    });
    inner.unwrap_or(word).to_owned()
}

fn add(words: &[&str]) -> Takes {
    let (mut all, mut tracked, mut ended) = (false, false, false);
    let mut paths = Vec::new();
    for word in arguments(words) {
        if ended || !word.starts_with('-') {
            paths.push(plain(word));
            continue;
        }
        match word {
            "--" => ended = true,
            "--all" | "--no-ignore-removal" => all = true,
            "--update" => tracked = true,
            // Asks, only shows, or stages no content.
            "--patch" | "--interactive" | "--edit" | "--dry-run" | "--intent-to-add"
            | "--refresh" => return Takes::Nothing,
            long if long.starts_with("--") => {}
            short if short.contains(['p', 'i', 'e', 'n', 'N']) => return Takes::Nothing,
            short => {
                all |= short.contains('A');
                tracked |= short.contains('u');
            }
        }
    }
    match (paths.is_empty(), all, tracked) {
        (false, _, _) => Takes::Paths(paths),
        (true, true, _) => Takes::All,
        (true, false, true) => Takes::Tracked,
        _ => Takes::Nothing,
    }
}

fn commit(words: &[&str]) -> Takes {
    let (mut tracked, mut include, mut ended) = (false, false, false);
    let mut paths = Vec::new();
    let words = arguments(words);
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        if ended || !word.starts_with('-') {
            paths.push(plain(word));
            continue;
        }
        match word {
            "--" => ended = true,
            "--all" => tracked = true,
            "--include" => include = true,
            "--patch" | "--interactive" => return Takes::Nothing,
            "--message" | "--file" | "--author" | "--date" | "--template" | "--reuse-message"
            | "--reedit-message" | "--fixup" | "--squash" | "--trailer" | "--cleanup" => {
                words.next();
            }
            long if long.starts_with("--") => {}
            short => {
                let letters = &short[1..];
                for (at, letter) in letters.char_indices() {
                    match letter {
                        'a' => tracked = true,
                        'i' => include = true,
                        'p' => return Takes::Nothing,
                        // The rest of the word is its value, or the next word is.
                        'm' | 'F' | 'C' | 'c' | 't' => {
                            if at + 1 == letters.len() {
                                words.next();
                            }
                            break;
                        }
                        // The rest of the word, if any, is its value.
                        'S' | 'u' => break,
                        _ => {}
                    }
                }
            }
        }
    }
    match (paths.is_empty(), tracked, include) {
        (_, true, _) => Takes::Tracked,
        (true, false, _) => Takes::Nothing,
        (false, false, true) => Takes::Paths(paths),
        (false, false, false) => Takes::Only(paths),
    }
}

/// `path` below the absolute `directory`, both with `/`, its `.` and `..` resolved.
fn joined(directory: &str, path: &str) -> String {
    let absolute = path.starts_with('/') || path.as_bytes().get(1) == Some(&b':');
    let whole = if absolute {
        path.to_owned()
    } else {
        format!("{directory}/{path}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Whether the pathspec `spec`, read in `directory` (`None` when the text does not name it) of
/// the checkout at `top`, names `file`, all absolute. One the text does not give, such as a
/// variable, names nothing. A pattern names what lies below its literal start.
fn names(spec: &str, directory: Option<&str>, top: &str, file: &str) -> bool {
    if spec.contains(['$', '`']) {
        return false;
    }
    let (directory, spec) = match spec.strip_prefix(":/") {
        Some(rest) => (Some(top), rest),
        None if spec.starts_with(':') => return false,
        None => (directory, spec),
    };
    let Some(directory) = directory else {
        return false;
    };
    let file = joined(top, file);
    if let Some(at) = spec.find(['*', '?', '[', '{']) {
        let start = &spec[..at];
        let below = joined(directory, start);
        let open = start.is_empty() || start.ends_with('/');
        return match open {
            true => below.is_empty() || file.starts_with(&format!("{below}/")),
            false => file.starts_with(&below),
        };
    }
    let named = joined(directory, spec);
    file == named || named.is_empty() || file.starts_with(&format!("{named}/"))
}

/// A file staged with other content than the working tree's.
#[derive(Debug, Clone, PartialEq)]
pub struct Partly {
    /// Its absolute path, with `/`.
    pub file: String,
    /// Whether the index still holds it: one staged as deleted and kept in the working tree
    /// is untracked.
    pub tracked: bool,
}

/// The files of `partly` a commit takes with their staged content: `calls` are the `git add`
/// calls of the same command before it, then the commit itself, each with the directory it runs
/// in, in the checkout at `top`.
pub fn staged_only<'a>(
    partly: &'a [Partly],
    calls: &[(Takes, Option<String>)],
    top: &str,
) -> Vec<&'a Partly> {
    let named = |paths: &[String], directory: &Option<String>, file: &Partly| {
        paths
            .iter()
            .any(|spec| names(spec, directory.as_deref(), top, &file.file))
    };
    // Words of a message the shell reading took for paths name no file, and restrict nothing.
    let restricted = calls.iter().any(|(takes, directory)| {
        matches!(takes, Takes::Only(paths) if partly.iter().any(|file| named(paths, directory, file)))
    });
    if restricted {
        return Vec::new();
    }
    partly
        .iter()
        .filter(|file| {
            !calls.iter().any(|(takes, directory)| match takes {
                Takes::Nothing => false,
                Takes::All => true,
                Takes::Tracked => file.tracked,
                Takes::Paths(paths) | Takes::Only(paths) => named(paths, directory, file),
            })
        })
        .collect()
}

/// Files a refusal names; more are counted.
const NAMED: usize = 5;

/// The refusal of a commit that takes `files`, covered by the checks `ids`, with staged content
/// other than the working tree's.
pub fn hold(files: &[String], ids: &[String], session: &str, at: &str) -> Value {
    let named: Vec<&str> = files.iter().take(NAMED).map(String::as_str).collect();
    let more = files.len() - named.len();
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    let reason = format!(
        "Craft holds this commit: {}{more} changed after being staged, so the commit would take content the declared commit-stage check{} {} did not read. Stage the current content with `git add`, or set the later edits aside with `git stash push --keep-index` to commit the staged one; then run `craft check --stage commit --session {session}{at}` and commit. (routing.commitGate: false turns this off.)",
        named.join(", "),
        if ids.len() == 1 { "" } else { "s" },
        ids.join(", "),
    );
    json!({"decision": "deny", "rule": "commit-gate", "reason": reason, "checks": ids})
}

#[cfg(test)]
mod tests;
