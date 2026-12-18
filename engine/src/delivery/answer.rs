//! The structural lookup a prompt asks for in so many words, and the cited answer a prompt
//! hook may deliver with its routing hint. Both abstain unless they are sure: a wrong answer
//! in the prompt costs more than none, and the runnable lookup stays in the hint either way.
use super::prompt::own;
use crate::values::js_space;
use serde_json::{Value, json};

/// Words that ask who calls something.
const CALLERS: &[&str] = &[
    "call", "calls", "called", "calling", "caller", "callers", "invoke", "invokes", "invoked",
    "invoking",
];
/// Words that ask where something is declared.
const DECLARATION: &[&str] = &[
    "declared",
    "declares",
    "declaration",
    "declarations",
    "defined",
    "defines",
    "definition",
    "definitions",
];

/// Words that ask where something is used: a prompt that asks them is not asking for a
/// declaration, even when it mentions one ("which files use it, apart from the one that
/// declares it?").
const USAGE: &[&str] = &[
    "use",
    "uses",
    "used",
    "using",
    "usage",
    "usages",
    "reference",
    "references",
    "referenced",
    "import",
    "imports",
    "imported",
    "importers",
    "depend",
    "depends",
    "dependents",
];

/// Extensions that make a dotted name a file rather than `Type.member`: `Policy.apply` is
/// code, `config.json` a file. A method named like an extension reads as a file and asks
/// nothing.
const EXTENSIONS: &[&str] = &[
    "c",
    "cc",
    "cfg",
    "cjs",
    "conf",
    "cpp",
    "cs",
    "css",
    "csv",
    "env",
    "go",
    "gradle",
    "h",
    "hpp",
    "htm",
    "html",
    "ini",
    "java",
    "js",
    "json",
    "jsx",
    "kt",
    "kts",
    "lock",
    "log",
    "md",
    "mjs",
    "php",
    "properties",
    "py",
    "rb",
    "rs",
    "scala",
    "scss",
    "sh",
    "sql",
    "swift",
    "toml",
    "ts",
    "tsx",
    "txt",
    "xml",
    "yaml",
    "yml",
];

/// Words that ask where a configuration key is set.
const SETTING: &[&str] = &[
    "set",
    "sets",
    "configure",
    "configured",
    "configures",
    "configuration",
    "config",
    "setting",
    "settings",
];
/// Words that ask which documents mention something.
const MENTIONS: &[&str] = &[
    "mention",
    "mentions",
    "mentioned",
    "mentioning",
    "doc",
    "docs",
    "document",
    "documents",
    "documented",
    "documentation",
    "link",
    "links",
    "linked",
];
/// Words that ask about architecture decision records.
const RECORDS: &[&str] = &["adr", "adrs"];
const DECISIONS: &[&str] = &["decision", "decisions"];
const RECORD_WORDS: &[&str] = &["record", "records", "architecture", "architectural"];
/// Words that make "ADR" a question about decisions rather than about code that models them.
const DECIDING: &[&str] = &[
    "decision",
    "decisions",
    "decide",
    "decides",
    "decided",
    "govern",
    "governs",
    "current",
    "supersede",
    "supersedes",
    "superseded",
];

fn file(name: &str) -> bool {
    !name.contains("::")
        && !name.contains('#')
        && name.rsplit_once('.').is_some_and(|(_, extension)| {
            EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
        })
}

/// Most rows an answer delivers; a longer answer stays with the runnable lookup.
pub const ROWS: usize = 10;
/// Most bytes of one serialized answer.
pub const ANSWER_BYTES: usize = 1600;
/// A decision record index is one row per record: titles and statuses together answer which
/// record is current, so it may run longer than a symbol answer.
const DECISION_ROWS: usize = 24;
const DECISION_BYTES: usize = 3200;
/// Records a decision lookup reads: fixtures are left out before the answer's bound applies.
const DECISION_LOOKUP: usize = 200;

/// Most rows a lookup for `ask` may return and still answer.
pub fn rows(ask: &str) -> usize {
    if ask == "decisions" {
        DECISION_LOOKUP
    } else {
        ROWS
    }
}

/// Directories that hold tests or their fixtures: a decision record there is test data, not a
/// decision of the project.
const TEST_DIRECTORIES: &[&str] = &[
    "test",
    "tests",
    "__tests__",
    "spec",
    "specs",
    "fixture",
    "fixtures",
    "__fixtures__",
    "testdata",
    "e2e",
];

/// Whether `path` lies under a test or fixture directory: one named in `TEST_DIRECTORIES`,
/// or ending in `-tests`, `_tests`, `-fixtures` or `_fixtures` (`integration-tests`).
fn under_tests(path: &str) -> bool {
    let mut directories = path.split('/').rev().skip(1);
    directories.any(|directory| {
        let directory = directory.to_ascii_lowercase();
        TEST_DIRECTORIES.contains(&directory.as_str())
            || ["-tests", "_tests", "-fixtures", "_fixtures"]
                .iter()
                .any(|suffix| directory.ends_with(suffix))
    })
}
const EXCERPT_CHARS: usize = 120;

const USE: &str = "Verified Project Intelligence rows from the current files with complete coverage of this scope: they answer this question without another search";
/// What a row matched by name claims, added to `USE` when an answer has one.
const BY_NAME: &str = "name rows spell the asked name in syntax, not a resolved target";

fn identifier(part: &str) -> bool {
    part.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && part
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

/// A token's code name: identifiers joined by `::`, `.` or `#`, optionally called as `()`.
/// A bare word counts only when it reads as code on its own (quoted, `snake_case` or
/// `camelCase`); "Checkout" in a sentence is a word, not a symbol.
fn code_name(token: &str) -> Option<String> {
    let token = token.trim_start_matches(['(', '[', '{', '"', '\'', '<']);
    let quoted = token.starts_with('`');
    let mut core = token.trim_start_matches('`');
    // Closing punctuation and brackets, but a call's own `()` stays.
    let core = loop {
        let trimmed =
            core.trim_end_matches(['`', '"', '\'', ']', '}', '>', '.', ',', ';', ':', '!', '?']);
        match trimmed.strip_suffix(')') {
            Some(rest) if !trimmed.ends_with("()") => core = rest,
            _ => break trimmed,
        }
    };
    let called = core.ends_with("()");
    let name = core.strip_suffix("()").unwrap_or(core);
    let qualified = name.contains("::") || name.contains(['.', '#']);
    let mut parts = name.split("::").flat_map(|part| part.split(['.', '#']));
    if name.is_empty() || file(name) || !parts.all(identifier) {
        return None;
    }
    let chars: Vec<char> = name.chars().collect();
    let camel = chars
        .windows(2)
        .any(|pair| pair[0].is_lowercase() && pair[1].is_uppercase());
    (quoted || called || qualified || camel || name.contains('_')).then(|| name.to_string())
}

/// A dotted configuration key spelled as code: `compilerOptions.strict`, `jobs.build.runs-on`.
/// Segments are letters, digits, `_` and `-`; a file name is not a key.
fn key_name(token: &str) -> Option<String> {
    let token = token.trim_start_matches(['(', '[', '{', '"', '\'', '<', '`']);
    let core = token.trim_end_matches([
        '`', '"', '\'', ']', '}', ')', '>', '.', ',', ';', ':', '!', '?',
    ]);
    let segment = |part: &str| {
        part.chars().next().is_some_and(char::is_alphabetic)
            && part
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    };
    (core.contains('.') && !file(core) && core.split('.').all(segment)).then(|| core.to_string())
}

/// A root-relative file path spelled as one token: `src/hono.ts`, `docs/adr/0001-x.md`.
fn path_name(token: &str) -> Option<String> {
    let token = token.trim_start_matches(['(', '[', '{', '"', '\'', '<', '`']);
    let core = token.trim_end_matches([
        '`', '"', '\'', ']', '}', ')', '>', '.', ',', ';', ':', '!', '?',
    ]);
    let core = core.strip_prefix("./").unwrap_or(core);
    (file(core)
        && core
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
        && core.split('/').all(|part| !part.is_empty() && part != ".."))
    .then(|| core.to_string())
}

/// The one distinct name `name` reads in `text`, or `None` for none or several.
fn one(text: &str, name: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut names = Vec::new();
    for found in text.split(js_space).filter_map(name) {
        if !names.contains(&found) {
            names.push(found);
        }
    }
    <[String; 1]>::try_from(names).ok().map(|[name]| name)
}

/// The structural lookup a prompt asks for and the one name it names: `callers` or
/// `declaration` of a code name, `decisions` for a question about decision records (answered
/// by the index of every record, `*`), `key` for where a dotted configuration key is set, or
/// `mentions` for the documents naming a code name or file. Competing questions or more than
/// one name ask nothing.
pub fn question(prompt: &str) -> Option<(&'static str, String)> {
    let own = own(prompt);
    let text: &str = &own;
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let asks = |set: &[&str]| words.iter().any(|word| set.contains(&word.as_str()));
    let symbol = match (asks(CALLERS), asks(DECLARATION)) {
        (true, false) => Some("callers"),
        (false, true) if !asks(USAGE) => Some("declaration"),
        (true, true) => return None,
        _ => None,
    };
    if let Some(ask) = symbol {
        return one(text, code_name).map(|name| (ask, name));
    }
    if words.iter().any(|w| w == "adrs")
        || asks(RECORDS) && asks(DECIDING)
        || asks(DECISIONS) && asks(RECORD_WORDS)
    {
        return Some(("decisions", "*".into()));
    }
    if asks(SETTING)
        && let Some(key) = one(text, key_name)
    {
        return Some(("key", key));
    }
    if asks(MENTIONS) && !asks(USAGE) {
        let names = one(text, code_name).into_iter().chain(one(text, path_name));
        return match names.collect::<Vec<_>>().as_slice() {
            [name] => Some(("mentions", name.clone())),
            _ => None,
        };
    }
    None
}

/// Why a hook withholds an answer: recorded with the lookup, never delivered to the model.
pub type Withheld = &'static str;

/// Every reason `answered` and `usages` give, for the telemetry that records them.
pub const WITHHELD: &[Withheld] = &[
    "not-indexed",
    "coverage-incomplete",
    "gaps-matched",
    "no-rows",
    "too-many-rows",
    "declaration-unresolved",
    "ambiguous-declaration",
    "qualifier-unresolved",
    "over-budget",
    "invalid-row",
];

/// The rows of a lookup result that answers for its whole scope: from verified evidence,
/// complete coverage, no literal gap match left to interpret and no further page.
fn complete_rows(result: &Value) -> Result<&[Value], Withheld> {
    complete_within(result, ROWS)
}

fn complete_within(result: &Value, most: usize) -> Result<&[Value], Withheld> {
    let route = &result["route"];
    let indexed = matches!(
        route["answeredBy"].as_str(),
        Some("intelligence" | "intelligence+locate")
    );
    let gaps = result["gapSearch"]["matches"]
        .as_array()
        .is_some_and(|matches| !matches.is_empty());
    // A literal search has no indexed rows to check: not being indexed is the reason.
    if !indexed {
        return Err("not-indexed");
    }
    let rows = result["results"].as_array().ok_or("invalid-row")?;
    if route["complete"] != true {
        Err("coverage-incomplete")
    } else if gaps {
        Err("gaps-matched")
    } else if rows.is_empty() {
        Err("no-rows")
    } else if !result["continuation"].is_null() || rows.len() > most {
        Err("too-many-rows")
    } else {
        Ok(rows.as_slice())
    }
}

/// Whether a lookup `result` can answer at all, before any further lookup is spent on it:
/// a callers result that is incomplete, empty or too large answers nothing whatever its
/// declaration says.
pub fn answerable(result: &Value) -> bool {
    complete_rows(result).is_ok()
}

/// The note a search gets when its lookup `result` could not be answered because the index
/// is not built yet: another refresh held it, its inventory is incomplete, or sources the
/// question needs are still pending. A disabled, unreadable or excluded index, or one that
/// covered the scope, is not waiting on indexing and gets no note. The note is the same
/// for every search, so a session hears it once until the index answers.
pub fn indexing(result: &Value) -> Option<Value> {
    waiting(result).map(|_| json!({"indexing": "not-ready"}))
}

/// Why a lookup `result` waits on indexing, as [`indexing`] decides it: `over-time` when this
/// lookup's own refresh ran out of time and deferred sources, `index-not-ready` otherwise.
pub fn waiting(result: &Value) -> Option<&'static str> {
    let route = &result["route"];
    let pending = route["detail"]["pending"]["count"]
        .as_u64()
        .is_some_and(|count| count > 0);
    let building = match route["reason"].as_str()? {
        "index-busy" | "inventory-incomplete" => true,
        "scope-gaps" | "gaps-searched" => pending,
        _ => false,
    };
    let deferred = result["refresh"]["deferred"]
        .as_u64()
        .is_some_and(|count| count > 0);
    building.then_some(if deferred {
        "over-time"
    } else {
        "index-not-ready"
    })
}

/// Whether the source at `path` is named by the qualifier's last segment: `Type` in
/// `Type.method` names `Type.java`, `module` in `module::fn` names `module.rs` or
/// `module/mod.rs`.
fn named_by(path: &str, qualifier: &str) -> bool {
    let last = ["::", ".", "#"]
        .iter()
        .filter_map(|separator| qualifier.rfind(separator).map(|at| at + separator.len()))
        .max()
        .map_or(qualifier, |start| &qualifier[start..]);
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or_default();
    let stem = file.split_once('.').map_or(file, |(stem, _)| stem);
    let stem = match stem {
        "mod" | "index" | "__init__" => parts.next().unwrap_or_default(),
        stem => stem,
    };
    stem == last
}

fn line(row: &Value) -> Option<String> {
    let path = row["path"].as_str()?;
    let number = row["line"].as_u64()?;
    let within = row["container"]["name"]
        .as_str()
        .map_or(String::new(), |name| format!(" in {name}"));
    let excerpt = row["excerpt"].as_str().unwrap_or_default().trim();
    let excerpt = match excerpt.char_indices().nth(EXCERPT_CHARS) {
        Some((end, _)) => format!("{}…", &excerpt[..end]),
        None => excerpt.to_string(),
    };
    // A decision record reads as its title and status, a key as its path and value.
    match (row["kind"].as_str(), row["name"].as_str()) {
        (Some("md:decision"), Some(title)) => {
            let status = row["target"].as_str().unwrap_or("no status");
            Some(format!("{path}:{number}: {title} [{status}]"))
        }
        (Some("config:key"), Some(key)) => {
            Some(format!("{path}:{number}{within}: {key}: {excerpt}"))
        }
        // A function passed as a value is not a call of it.
        (Some(kind), _) if kind.ends_with("references-syntax") => {
            Some(format!("{path}:{number}{within}: {excerpt} [reference]"))
        }
        _ => Some(format!("{path}:{number}{within}: {excerpt}")),
    }
}

/// The cited answer a hook may deliver for `ask` about `value`, from the lookup `result` and,
/// for callers, the `declarations` lookup of the same name. Callers answer only for a name
/// declared exactly once in the index, and a qualified name must also name the declaring
/// source; even then a row only spells that name, its target unresolved. Anything less
/// certain, larger or incomplete answers nothing, and says why.
pub fn answered(
    ask: &str,
    value: &str,
    result: &Value,
    declarations: Option<&Value>,
) -> Result<Value, Withheld> {
    let found = complete_within(result, rows(ask))?;
    let qualifier = result["route"]["qualifier"].as_str();
    let owned = |row: &Value| {
        qualifier.is_none_or(|qualifier| {
            row["path"]
                .as_str()
                .is_some_and(|path| named_by(path, qualifier))
        })
    };
    let rows: Vec<&Value> = match ask {
        "callers" => {
            let declared = declarations
                .ok_or("declaration-unresolved")
                .and_then(complete_rows)
                .map_err(|reason| match reason {
                    // More declarations than an answer holds.
                    "too-many-rows" => "ambiguous-declaration",
                    _ => "declaration-unresolved",
                })?;
            match declared {
                [declaration] if owned(declaration) => found.iter().collect(),
                [_] => return Err("qualifier-unresolved"),
                _ => return Err("ambiguous-declaration"),
            }
        }
        "declaration" => found.iter().filter(|row| owned(row)).collect(),
        "mentions" | "key" => found.iter().collect(),
        "decisions" => found
            .iter()
            .filter(|row| !row["path"].as_str().is_some_and(under_tests))
            .collect(),
        _ => return Err("invalid-row"),
    };
    if rows.is_empty() {
        // Every declaration lies outside the sources the qualifier names.
        return Err(if ask == "declaration" {
            "qualifier-unresolved"
        } else {
            "no-rows"
        });
    }
    if ask == "decisions" && rows.len() > DECISION_ROWS {
        return Err("too-many-rows");
    }
    let left_out = found.len() - rows.len();
    // A row of unknown kind claims no more than its name.
    let basis = |row: &Value| match (row["basis"].as_str(), row["kind"].as_str()) {
        (Some("parsed"), _) => "parsed",
        (Some(_), _) | (None, None) => "name",
        (None, Some(kind)) => crate::basis(kind),
    };
    let mixed = rows.iter().any(|row| basis(row) != basis(rows[0]));
    let lines = rows
        .iter()
        .map(|row| {
            let line = line(row)?;
            Some(if mixed && basis(row) == "name" {
                format!("{line} [by name]")
            } else {
                line
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or("invalid-row")?;
    let by_name = rows.iter().any(|row| basis(row) == "name");
    let mut answer = json!({
        "question": format!("{ask} {value}"),
        "scopes": result["route"]["scopes"],
        "complete": true,
        "rows": lines,
        "basis": if mixed { "mixed" } else { basis(rows[0]) },
        "use": if by_name { format!("{USE}; {BY_NAME}") } else { USE.to_string() },
    });
    if ask == "decisions" && left_out > 0 {
        answer["leftOut"] = json!(format!(
            "{left_out} records under test or fixture directories"
        ));
    }
    let bound = if ask == "decisions" {
        DECISION_BYTES
    } else {
        ANSWER_BYTES
    };
    bounded(answer, bound)
}

/// What a search the model ran asks of a hook lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    /// No search of the project: another command, or a file listing.
    None,
    /// A search no lookup answers, and why: one of [`SEARCH_SKIPS`].
    Skipped(&'static str),
    /// A search for one literal code name.
    Name(String),
}

/// Why a search a hook recognized gets no lookup: it reads another command's output, its
/// pattern is not one literal code name, or Craft does not read its form (a wrapper, a
/// program path, several searches or patterns, an inverted match, a pattern file).
pub const SEARCH_SKIPS: &[&str] = &["not-code", "not-identifier", "unsupported-form"];

/// The one code name a search the model ran looks for: a Grep tool `pattern`, or the first
/// `rg`, `grep` or `git grep` of a shell `command`. Only a literal identifier (optionally
/// qualified with `.` or `::`, word-bounded or followed by `(`) names something; a regex,
/// several patterns, an inverted match or a pattern file name nothing.
pub fn searched(pattern: Option<&str>, command: Option<&str>) -> Option<String> {
    match search(pattern, command) {
        Search::Name(name) => Some(name),
        _ => None,
    }
}

/// What a Grep tool `pattern` or a shell `command` searches for, or why it names nothing a
/// lookup answers.
pub fn search(pattern: Option<&str>, command: Option<&str>) -> Search {
    match pattern.filter(|p| !p.is_empty()) {
        Some(pattern) => match literal_name(pattern) {
            Some(name) => Search::Name(name),
            None => Search::Skipped("not-identifier"),
        },
        None => command.map_or(Search::None, shell_search),
    }
}

fn literal_name(pattern: &str) -> Option<String> {
    let core = pattern.strip_prefix("\\b").unwrap_or(pattern);
    let core = core.strip_suffix("\\b").unwrap_or(core);
    let core = ["\\(", "("]
        .iter()
        .find_map(|call| core.strip_suffix(call))
        .unwrap_or(core);
    let core = core.strip_suffix("\\b").unwrap_or(core);
    let mut parts = core.split("::").flat_map(|part| part.split('.'));
    (core.chars().count() >= 3 && !file(core) && parts.all(identifier)).then(|| core.to_string())
}

/// Shell words with plain quoting; `None` for an unterminated quote.
fn words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            // Inside double quotes Bash keeps a backslash unless it escapes one of these.
            (Some('"'), '\\') => {
                let word = word.get_or_insert_default();
                match chars.next() {
                    Some('\n') => {}
                    Some(next @ ('$' | '`' | '"' | '\\')) => word.push(next),
                    next => {
                        word.push('\\');
                        word.extend(next);
                    }
                }
            }
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, '\\') => word.get_or_insert_default().extend(chars.next()),
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, '|' | ';' | '&') => {
                words.extend(word.take());
                words.push(c.to_string());
            }
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// Options whose value is the next word, for `rg` and for `grep`/`git grep`.
const RG_VALUED: &[&str] = &[
    "-A",
    "-B",
    "-C",
    "-g",
    "-t",
    "-T",
    "-m",
    "-M",
    "-j",
    "-r",
    "--glob",
    "--iglob",
    "--type",
    "--type-not",
    "--max-count",
    "--context",
    "--after-context",
    "--before-context",
    "--replace",
    "--threads",
    "--sort",
    "--color",
    "--colors",
    "--max-columns",
];
const GREP_VALUED: &[&str] = &[
    "-A",
    "-B",
    "-C",
    "-m",
    "-d",
    "-D",
    "--max-count",
    "--context",
    "--after-context",
    "--before-context",
    "--max-depth",
    "--color",
    "--colour",
];

/// Shell segments, each with whether a single `|` feeds it another command's output.
fn segments(words: &[String]) -> Vec<(bool, &[String])> {
    let separator = |word: &String| matches!(word.as_str(), "|" | ";" | "&");
    let mut segments = Vec::new();
    let mut start = 0;
    for end in (0..=words.len()).filter(|&i| i == words.len() || separator(&words[i])) {
        let piped = start >= 1 && words[start - 1] == "|" && (start < 2 || words[start - 2] != "|");
        if end > start {
            segments.push((piped, &words[start..end]));
        }
        start = end + 1;
    }
    segments
}

/// Programs that search file contents. Only `rg`, `grep` and `git grep` spelled bare are read;
/// the others, and a program path, are recognized searches of a form Craft does not read.
const SEARCHERS: &[&str] = &["rg", "grep", "egrep", "fgrep"];

/// Commands that run the command after them (with their own options first).
const WRAPPERS: &[&str] = &[
    "sudo", "doas", "env", "command", "exec", "time", "nice", "nohup", "xargs", "npx", "timeout",
];

/// Shells whose `-c` script is a command line of its own.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash"];

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// How a shell segment runs a search: `Some(true)` for one Craft reads (bare `rg`, `grep` or
/// `git grep` first), `Some(false)` for one behind a wrapper, a program path, an assignment or
/// a shell's `-c` script, `None` for no search. `rg --files` lists files and searches nothing.
fn segment_search(segment: &[String]) -> Option<bool> {
    let [first, rest @ ..] = segment else {
        return None;
    };
    let listing = rest.iter().any(|w| w == "--files" || w == "--type-list");
    if SEARCHERS.contains(&base(first)) {
        return (!listing || base(first) != "rg").then_some(first == "rg" || first == "grep");
    }
    if base(first) == "git" {
        // `git grep` is read; options before `grep` (`-C dir`, `-c key=value`) are a wrapper.
        let grep = rest.iter().position(|w| w == "grep")?;
        let options = rest[..grep].iter().all(|w| w.starts_with('-'))
            || rest[..grep].len() == 2 && matches!(rest[0].as_str(), "-C" | "-c");
        return options.then_some(grep == 0 && first == "git");
    }
    if SHELLS.contains(&base(first)) {
        let script = rest.iter().position(|w| w == "-c" || w == "-lc")?;
        let wrapped = rest
            .get(script + 1)
            .is_some_and(|script| !matches!(shell_search(script), Search::None));
        return wrapped.then_some(false);
    }
    // The wrapped command starts after the wrapper's own options and their values.
    let wrapper = WRAPPERS.contains(&base(first)) || first.contains('=') && !first.starts_with('-');
    let wrapped = (0..rest.len()).any(|at| segment_search(&rest[at..]).is_some());
    (wrapper && wrapped).then_some(false)
}

fn shell_search(command: &str) -> Search {
    match shell_read(command) {
        Ok((pattern, _)) => match literal_name(&pattern) {
            Some(name) => Search::Name(name),
            None => Search::Skipped("not-identifier"),
        },
        Err(search) => search,
    }
}

/// Where a shell search reads, relative to the shell's directory: the folder a `cd` before it
/// moves to, joined with each file or folder it names, or that folder alone when it names none.
/// `None` when Craft cannot tell: `cd` with no folder or `-`, a path the shell expands (`~`,
/// `$VAR`), or a command that is no search a lookup answers.
pub fn search_places(command: &str) -> Option<Vec<String>> {
    shell_read(command).ok()?.1
}

/// A path the shell rewrites before the command sees it.
fn expanded(path: &str) -> bool {
    path.starts_with('~') || path.contains('$') || path.contains('`')
}

/// The one search of a shell command a lookup could answer: its pattern and where it reads
/// (see [`search_places`]), or the [`Search`] it is instead.
fn shell_read(command: &str) -> Result<(String, Option<Vec<String>>), Search> {
    let Some(words) = words(command) else {
        // An unterminated quote: a search Craft cannot read when a word names a searcher.
        let named = command
            .split(|c: char| c.is_whitespace() || "|;&'\"".contains(c))
            .any(|word| SEARCHERS.contains(&base(word)));
        return Err(if named {
            Search::Skipped("unsupported-form")
        } else {
            Search::None
        });
    };
    let segments = segments(&words);
    let mut searches = segments
        .iter()
        .enumerate()
        .filter_map(|(at, (piped, segment))| {
            Some((at, *piped, *segment, segment_search(segment)?))
        });
    let Some((at, piped, segment, read)) = searches.next() else {
        return Err(Search::None);
    };
    if !read || searches.next().is_some() {
        return Err(Search::Skipped("unsupported-form"));
    }
    let (piped, valued, arguments) = match segment {
        [program, rest @ ..] if program == "rg" => (piped, RG_VALUED, rest),
        [program, rest @ ..] if program == "grep" => (piped, GREP_VALUED, rest),
        [_, _, rest @ ..] => (false, GREP_VALUED, rest),
        _ => return Err(Search::Skipped("unsupported-form")),
    };
    let unsupported = || Err(Search::Skipped("unsupported-form"));
    let mut patterns = Vec::new();
    let mut positional = Vec::new();
    let mut rest = arguments.iter();
    let mut options = true;
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--" if options => options = false,
            "-e" | "--regexp" if options => match rest.next() {
                Some(pattern) => patterns.push(pattern),
                None => return unsupported(),
            },
            "-v" | "--invert-match" | "-f" | "--file" if options => return unsupported(),
            flag if options && valued.contains(&flag) => {
                if rest.next().is_none() {
                    return unsupported();
                }
            }
            flag if options && flag.starts_with('-') && flag.len() > 1 => {
                // Combined short flags: an inverted match or a pattern file names nothing.
                if !flag.starts_with("--") && flag[1..].contains(['v', 'f', 'e']) {
                    return unsupported();
                }
            }
            _ => positional.push(word),
        }
    }
    let (pattern, operands) = match (patterns.as_slice(), positional.split_first()) {
        ([pattern], _) => (*pattern, &positional[..]),
        ([], Some((pattern, files))) => (*pattern, files),
        _ => return unsupported(),
    };
    // A piped search without a file operand reads the other command's output, not the
    // repository.
    if piped && operands.is_empty() {
        return Err(Search::Skipped("not-code"));
    }
    // Each `cd` before the search moves the folder it runs in.
    let mut directory = Some(String::new());
    for (_, earlier) in &segments[..at] {
        directory = match earlier {
            [cd, folder] if (cd == "cd" || cd == "pushd") && folder != "-" && !expanded(folder) => {
                directory.map(|directory| joined(&directory, folder))
            }
            [cd, ..] if cd == "cd" || cd == "pushd" => None,
            _ => directory,
        };
    }
    let places = directory.and_then(|directory| {
        if operands.is_empty() {
            return Some(vec![if directory.is_empty() {
                ".".into()
            } else {
                directory
            }]);
        }
        operands
            .iter()
            .map(|operand| (!expanded(operand)).then(|| joined(&directory, operand)))
            .collect()
    });
    Ok((pattern.to_string(), places))
}

/// `path` read from `directory` (empty for the shell's own); an absolute path stands alone.
fn joined(directory: &str, path: &str) -> String {
    let absolute = path.starts_with(['/', '\\']) || path.get(1..2) == Some(":");
    if directory.is_empty() || absolute {
        path.to_string()
    } else {
        format!("{}/{path}", directory.trim_end_matches('/'))
    }
}

/// The answer a search for `value` gets: its one declaration and its callers, from complete
/// `callers` and `declarations` lookups. Anything `answered` would not certify answers nothing,
/// for the reason it gives.
pub fn usages(
    value: &str,
    callers: &Value,
    declarations: Option<&Value>,
) -> Result<Value, Withheld> {
    let mut answer = answered("callers", value, callers, declarations)?;
    let declared = declarations
        .ok_or("declaration-unresolved")
        .and_then(complete_rows)?;
    let declaration = declared.first().and_then(line).ok_or("invalid-row")?;
    answer["declaration"] = json!(declaration);
    bounded(answer, ANSWER_BYTES)
}

fn bounded(answer: Value, bound: usize) -> Result<Value, Withheld> {
    if answer.to_string().len() <= bound {
        Ok(answer)
    } else {
        Err("over-budget")
    }
}

#[cfg(test)]
mod tests;
