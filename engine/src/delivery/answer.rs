//! The structural lookup a prompt asks for in so many words, and the cited answer a prompt
//! hook may deliver with its routing hint. Both abstain unless they are sure: a wrong answer
//! in the prompt costs more than none, and the runnable lookup stays in the hint either way.
use super::prompt::own;
use crate::values::js_space;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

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
    /// A search for the declaration of one code name (`fn walk`, `class Store`).
    Declaration(String),
    /// A search for two to [`NAMES`] code names at once (`walk\|run`), each marked `true`
    /// when the search asks for its declaration.
    Names(Vec<(String, bool)>),
}

/// Most code names one search's answer looks up.
pub const NAMES: usize = 4;
/// Most bytes of the answers of one search for several names.
pub const SEVERAL_BYTES: usize = 2 * ANSWER_BYTES;

/// Why a search a hook recognized gets no lookup: it reads another command's output, its
/// pattern is not one literal code name, or Craft does not read its form (a wrapper that may
/// run another program, a program path, several searches or patterns, an inverted match, a
/// pattern file, a pattern built at run time).
pub const SEARCH_SKIPS: &[&str] = &["not-code", "not-identifier", "unsupported-form"];

/// The one code name a search the model ran looks for: a Grep tool `pattern`, or the one
/// `rg`, `grep`, `git grep` or `Select-String` of a shell `command`, read through the wrappers
/// and shells that run it. Only a literal identifier (optionally qualified with `.` or `::`,
/// word-bounded or followed by `(`) names something; a regex, several patterns, an inverted
/// match or a pattern file name nothing.
pub fn searched(pattern: Option<&str>, command: Option<&str>) -> Option<String> {
    match search(pattern, command) {
        Search::Name(name) | Search::Declaration(name) => Some(name),
        _ => None,
    }
}

/// What a Grep tool `pattern` or a shell `command` searches for, or why it names nothing a
/// lookup answers. The command is read as Bash; see [`search_in`] for a PowerShell tool.
pub fn search(pattern: Option<&str>, command: Option<&str>) -> Search {
    search_in(pattern, command, false)
}

/// [`search`], with the command read as PowerShell when the host's tool runs `powershell`.
pub fn search_in(pattern: Option<&str>, command: Option<&str>, powershell: bool) -> Search {
    match (pattern.filter(|p| !p.is_empty()), command) {
        (Some(pattern), _) => named(pattern, false),
        (None, Some(command)) => match shell::read(command, powershell) {
            Ok(read) => named(&read.pattern, read.literal),
            Err(Search::Skipped("unsupported-form")) if !powershell => {
                each_search(command).unwrap_or(Search::Skipped("unsupported-form"))
            }
            Err(search) => search,
        },
        (None, None) => Search::None,
    }
}

/// The code names a Bash line of several searches looks for (`rg -n walk src; rg -n run
/// lib`): every name of every search, when each search is one Craft reads and the names are
/// at most [`NAMES`]. A search in it for no code name adds none.
fn each_search(command: &str) -> Option<Search> {
    let reads = shell::read_all(command).filter(|reads| reads.len() > 1)?;
    let mut names: Vec<(String, bool)> = Vec::new();
    for read in reads {
        let found = match named(&read.pattern, read.literal) {
            Search::Name(name) => vec![(name, false)],
            Search::Declaration(name) => vec![(name, true)],
            Search::Names(found) => found,
            _ => Vec::new(),
        };
        for (name, declaration) in found {
            match names.iter_mut().find(|(known, _)| *known == name) {
                Some(known) => known.1 |= declaration,
                None => names.push((name, declaration)),
            }
        }
    }
    match names.as_slice() {
        [] => None,
        [(name, false)] => Some(Search::Name(name.clone())),
        [(name, true)] => Some(Search::Declaration(name.clone())),
        _ if names.len() <= NAMES => Some(Search::Names(names)),
        _ => None,
    }
}

/// What a search `pattern` looks for: one name, one declaration, several names, or nothing a
/// lookup answers.
fn named(pattern: &str, literal: bool) -> Search {
    let names = literal_name(pattern, literal)
        .map(|name| vec![name])
        .or_else(|| alternation(pattern, literal));
    match names.as_deref() {
        Some([(name, false)]) => Search::Name(name.clone()),
        Some([(name, true)]) => Search::Declaration(name.clone()),
        Some(names) if !names.is_empty() => Search::Names(names.to_vec()),
        _ => Search::Skipped("not-identifier"),
    }
}

/// A search as `search-read` reports it.
fn described(search: Search) -> Value {
    match search {
        Search::Name(name) => json!({"search": "name", "name": name}),
        Search::Declaration(name) => json!({"search": "name", "name": name, "declaration": true}),
        Search::Names(names) => json!({"search": "names", "names": names
            .iter()
            .map(|(name, declaration)| json!({"name": name, "declaration": declaration}))
            .collect::<Vec<_>>()}),
        Search::Skipped(reason) => json!({"search": "skipped", "reason": reason}),
        Search::None => json!({"search": "none"}),
    }
}

/// How a hook reads a shell `command`, for evaluating which searches it answers: `{"search":
/// "name" | "names" | "skipped" | "none", "name"?, "names"?, "declaration"?, "reason"?, "pattern"?, "literal"?, "places"?}`. The
/// pattern is the one the hook would look up, kept also when it names no identifier, so a
/// skipped search can be told apart by what it looks for. Nothing here is delivered to a model.
pub fn reading(command: &str, powershell: bool) -> Value {
    let read = shell::read(command, powershell);
    let mut out = described(search_in(None, Some(command), powershell));
    if let Ok(read) = read {
        out["pattern"] = json!(read.pattern);
        out["literal"] = json!(read.literal);
        out["places"] = json!(read.places);
    }
    // A line of several searches is one form the hook does not read; each search in it is
    // read on its own for what it looks for.
    let each = if powershell {
        Vec::new()
    } else {
        shell::read_each(command)
    };
    if each.len() > 1 {
        out["searches"] = json!(
            each.into_iter()
                .map(|read| match read {
                    Ok(read) => {
                        let mut one = described(named(&read.pattern, read.literal));
                        one["pattern"] = json!(read.pattern);
                        one["literal"] = json!(read.literal);
                        one["places"] = json!(read.places);
                        one
                    }
                    Err(search) => described(search),
                })
                .collect::<Vec<_>>()
        );
    }
    out
}

/// A search for one declaration: an optional `^`, modifiers, one declaration keyword, space in
/// any regular-expression spelling, and one name, optionally before a call's parenthesis, a
/// generic `<` or a word bound. `pub fn walk`, `^class Store`, `export const TAX_RATE`.
static DECLARES_ONE: LazyLock<Regex> = LazyLock::new(|| {
    let space = r"(?:\s|\\s[+*]?|\[\[:space:\]\][+*]?)+";
    let modifier = r"(?:pub(?:\\?\((?:crate|super|self)\\?\))?|export|default|async|static|public|private|protected|internal|final|abstract|sealed|open|override|unsafe|const|extern|data|inline)";
    let keyword = r"(?:fn|struct|enum|trait|union|mod|type|const|static|let|var|val|class|interface|record|object|def|function|func|macro_rules!)";
    Regex::new(&format!(
        r"^\^?(?:{space})?(?:{modifier}{space})*{keyword}{space}(?:\\b)?([A-Za-z_$][A-Za-z0-9_$]*)(?:\\b|\\?\(|<|{space})*$"
    ))
    .expect("declaration pattern")
});

/// The code name a pattern spells: as a regular expression an identifier optionally between
/// `\b`s or before `\(`, as a `literal` string only the identifier, optionally before `(`;
/// either way, the name one declaration declares (see [`DECLARES_ONE`]), marked `true`.
fn literal_name(pattern: &str, literal: bool) -> Option<(String, bool)> {
    let declared = DECLARES_ONE
        .captures(pattern)
        .filter(|_| !literal || !pattern.contains('\\'))
        .map(|captures| captures[1].to_string());
    if let Some(name) = declared {
        return (name.chars().count() >= 3).then_some((name, true));
    }
    let core = if literal {
        pattern.strip_suffix('(').unwrap_or(pattern)
    } else {
        let core = pattern.strip_prefix("\\b").unwrap_or(pattern);
        let core = core.strip_suffix("\\b").unwrap_or(core);
        let core = ["\\(", "("]
            .iter()
            .find_map(|call| core.strip_suffix(call))
            .unwrap_or(core);
        core.strip_suffix("\\b").unwrap_or(core)
    };
    let mut parts = core.split("::").flat_map(|part| part.split('.'));
    (core.chars().count() >= 3 && !file(core) && parts.all(identifier))
        .then(|| (core.to_string(), false))
}

/// Where a shell search reads, relative to the shell's directory: the folder a `cd` or a
/// wrapper (`git -C`, `env -C`, a shell's working directory) moves it to, joined with each file
/// or folder it names, or that folder alone when it names none. `None` when Craft cannot tell:
/// `cd` with no folder or `-`, a path the shell expands (`~`, `$VAR`), or a command that is no
/// search a lookup answers. A line of several searches reads every place each of them reads.
pub fn search_places(command: &str) -> Option<Vec<String>> {
    search_places_in(command, false)
}

/// [`search_places`], with the command read as PowerShell when `powershell`.
pub fn search_places_in(command: &str, powershell: bool) -> Option<Vec<String>> {
    match shell::read(command, powershell) {
        Ok(read) => read.places,
        // Several searches read every place any of them reads.
        Err(Search::Skipped("unsupported-form")) if !powershell => {
            let reads = shell::read_all(command).filter(|reads| reads.len() > 1)?;
            let mut places = Vec::new();
            for read in reads {
                places.extend(read.places?);
            }
            Some(places)
        }
        Err(_) => None,
    }
}

/// What an answer of a name nobody calls says of its other uses.
const UNCALLED: &str = "no call or by-name use of it is indexed in this scope; reads of its value are not indexed, so the search's own lines show them";

/// What a declaration answer says of callers more than an answer holds.
const MANY_CALLERS: &str = "more callers than an answer holds; the search's own lines show them";

/// The answer a search for `value` gets: its one declaration and its callers, from complete
/// `callers` and `declarations` lookups, or, when nothing calls it or passes it by name, its
/// one declaration alone. A search for its `declaration` (`fn walk`) is answered with every
/// declaration of it, with the callers only where there is one and they fit. Anything
/// `answered` would not certify answers nothing, for the reason it gives.
pub fn usages(
    value: &str,
    declaration: bool,
    callers: &Value,
    declarations: Option<&Value>,
) -> Result<Value, Withheld> {
    usages_within(value, declaration, callers, declarations, None)
}

/// [`usages`] for a search that reads only some of the project's files or folders, with
/// `callers` looked up within them and `declarations` across the whole project: a callers
/// answer still needs the one declaration of the name anywhere. A search for the declaration
/// of a name the project declares more than once is answered with the `scoped` declarations
/// lookup: the ones in those places, without callers. A name nothing calls there is answered
/// with its one declaration only when that lies there.
pub fn usages_within(
    value: &str,
    declaration: bool,
    callers: &Value,
    declarations: Option<&Value>,
    scoped: Option<&Value>,
) -> Result<Value, Withheld> {
    match scoped {
        Some(scoped) if declaration => declared(value, callers, Some(scoped)),
        _ => usages_found(value, declaration, callers, declarations),
    }
}

fn usages_found(
    value: &str,
    declaration: bool,
    callers: &Value,
    declarations: Option<&Value>,
) -> Result<Value, Withheld> {
    let called = answered("callers", value, callers, declarations);
    if declaration && !matches!(called, Ok(_) | Err("no-rows")) {
        return declared(value, callers, declarations);
    }
    let mut answer = match called {
        Err("no-rows") => {
            let mut answer = match uncalled(value, declarations) {
                // A search for a declaration gets every one, called or not.
                Err("ambiguous-declaration") if declaration => {
                    return declared(value, callers, declarations);
                }
                answer => answer?,
            };
            // "Nothing calls it here" says nothing of a declaration outside the places searched,
            // and "here" is where the callers were looked up.
            let scopes = &callers["route"]["scopes"];
            if !declared_within(declarations, scopes) {
                return Err("no-rows");
            }
            if !scopes.is_null() {
                answer["scopes"] = scopes.clone();
            }
            return Ok(answer);
        }
        answer => answer?,
    };
    let declared = declarations
        .ok_or("declaration-unresolved")
        .and_then(complete_rows)?;
    let declaration = declared.first().and_then(line).ok_or("invalid-row")?;
    answer["declaration"] = json!(declaration);
    bounded(answer, ANSWER_BYTES)
}

/// The code names an alternation of two to [`NAMES`] of them spells, each as
/// [`literal_name`] reads it: `walk\|run` in grep's basic syntax, `walk|run` otherwise,
/// optionally in one group between word bounds. A repeated name counts once; a fixed string
/// has no alternation.
fn alternation(pattern: &str, literal: bool) -> Option<Vec<(String, bool)>> {
    if literal {
        return None;
    }
    let core = pattern.strip_prefix("\\b").unwrap_or(pattern);
    let core = core.strip_suffix("\\b").unwrap_or(core);
    let core = ["(?:", "\\(", "("]
        .iter()
        .find_map(|open| core.strip_prefix(open))
        .and_then(|inner| {
            ["\\)", ")"]
                .iter()
                .find_map(|close| inner.strip_suffix(close))
        })
        .unwrap_or(core);
    let parts: Vec<&str> = if core.contains("\\|") {
        core.split("\\|").collect()
    } else {
        core.split('|').collect()
    };
    if !(2..=NAMES).contains(&parts.len()) {
        return None;
    }
    let mut names: Vec<(String, bool)> = Vec::new();
    for part in parts {
        let (name, declaration) = literal_name(part, false)?;
        match names.iter_mut().find(|(known, _)| *known == name) {
            Some(known) => known.1 |= declaration,
            None => names.push((name, declaration)),
        }
    }
    Some(names)
}

/// The answers to a search for several names, in the order it names them, as many as fit in
/// [`SEVERAL_BYTES`]; `unanswered` gives each name without one and why, `leftOut` the
/// questions answered but not delivered. Nothing when no name has an answer that fits.
pub fn several(found: Vec<Value>, unanswered: &[(String, Withheld)]) -> Result<Value, Withheld> {
    let mut answers = Vec::new();
    let mut left_out = Vec::new();
    let mut bytes = 0;
    for answer in found {
        let size = answer.to_string().len();
        if bytes + size <= SEVERAL_BYTES {
            bytes += size;
            answers.push(answer);
        } else {
            left_out.push(answer["question"].clone());
        }
    }
    if answers.is_empty() {
        return Err(unanswered.first().map_or("over-budget", |(_, why)| why));
    }
    let mut out = json!({"answers": answers});
    if !unanswered.is_empty() {
        out["unanswered"] = unanswered
            .iter()
            .map(|(name, why)| (name.clone(), json!(why)))
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    if !left_out.is_empty() {
        out["leftOut"] = json!(left_out);
    }
    Ok(out)
}

/// Whether a declarations lookup could add to a `callers` lookup `result`: it is complete,
/// whether it answers, found nothing, or found more than an answer holds.
pub fn declarations_help(result: &Value) -> bool {
    matches!(
        complete_rows(result),
        Ok(_) | Err("no-rows" | "too-many-rows")
    )
}

/// Whether a complete declarations lookup `result` found exactly one declaration.
pub fn declared_once(result: &Value) -> bool {
    complete_rows(result).is_ok_and(|rows| rows.len() == 1)
}

/// The declarations of `value` a search for its declaration asked for, when its callers do
/// not make one answer with them: several declarations, or more callers than fit.
fn declared(value: &str, callers: &Value, declarations: Option<&Value>) -> Result<Value, Withheld> {
    let declarations = declarations.ok_or("declaration-unresolved")?;
    let mut answer = answered("declaration", value, declarations, None)?;
    if answer["rows"]
        .as_array()
        .is_some_and(|rows| rows.len() == 1)
        && matches!(complete_rows(callers), Err("too-many-rows"))
    {
        answer["callers"] = json!(MANY_CALLERS);
    }
    bounded(answer, ANSWER_BYTES)
}

/// The one declaration of a name nothing calls or passes by name, such as a constant or a
/// type: the answer to where it is declared, saying which uses the index does not hold.
fn uncalled(value: &str, declarations: Option<&Value>) -> Result<Value, Withheld> {
    let declarations = declarations.ok_or("no-rows")?;
    let mut answer =
        answered("declaration", value, declarations, None).map_err(|reason| match reason {
            "too-many-rows" => "ambiguous-declaration",
            reason => reason,
        })?;
    if answer["rows"].as_array().is_none_or(|rows| rows.len() != 1) {
        return Err("ambiguous-declaration");
    }
    answer["uses"] = json!(UNCALLED);
    bounded(answer, ANSWER_BYTES)
}

/// Whether every declaration row lies in the `scopes` a lookup searched; no scopes is the
/// whole project.
fn declared_within(declarations: Option<&Value>, scopes: &Value) -> bool {
    let scopes: Vec<String> = scopes
        .as_array()
        .map(|scopes| {
            scopes
                .iter()
                .filter_map(|scope| scope.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if scopes.is_empty() {
        return true;
    }
    declarations
        .and_then(|result| result["results"].as_array())
        .is_some_and(|rows| {
            rows.iter().all(|row| {
                row["path"]
                    .as_str()
                    .is_some_and(|path| crate::discovery::question::within(path, &scopes))
            })
        })
}

fn bounded(answer: Value, bound: usize) -> Result<Value, Withheld> {
    if answer.to_string().len() <= bound {
        Ok(answer)
    } else {
        Err("over-budget")
    }
}

mod shell;

#[cfg(test)]
mod tests;
