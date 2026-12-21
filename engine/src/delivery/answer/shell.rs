//! The one search a shell command the model ran makes: `rg`, `grep`, `git grep` or
//! PowerShell's `Select-String`, read through the wrappers and shells that run it, with its
//! pattern and the places it reads. Nothing is run to read it: a command whose program,
//! pattern, options or folder its words alone do not settle is a search of a form Craft does
//! not read, and a command it builds at run time is no search it can name.

use super::Search;

/// What a search reads: its pattern, whether that is a literal string rather than a regular
/// expression, and where it reads (see [`super::search_places`]).
pub(super) struct Read {
    pub pattern: String,
    pub literal: bool,
    pub places: Option<Vec<String>>,
}

impl Read {
    /// The places of a search run in `folder` (empty for the shell's own; `None` unknown).
    fn within(self, folder: Option<&str>) -> Self {
        let places = match (folder, self.places) {
            (Some(folder), Some(places)) => {
                Some(places.iter().map(|place| joined(folder, place)).collect())
            }
            _ => None,
        };
        Self { places, ..self }
    }
}

/// A shell word, and whether the shell rewrites it before the command sees it: an unquoted or
/// double-quoted expansion (`$NAME`, `${…}`, `$(…)`, a backquote), an unquoted leading `~`, or
/// in Bash an unquoted backslash before a letter or digit, which drops the backslash a
/// Windows path (`..\sibling`) needs. `separator` marks an unquoted `|`, `;`, `&`, `(` or `)`.
#[derive(Debug)]
pub(super) struct Word {
    pub(super) text: String,
    expands: bool,
    separator: bool,
}

impl Word {
    fn is(&self, text: &str) -> bool {
        !self.separator && self.text == text
    }
}

fn open(word: &mut Option<Word>) -> &mut Word {
    word.get_or_insert_with(|| Word {
        text: String::new(),
        expands: false,
        separator: false,
    })
}

fn separator(c: char) -> Word {
    Word {
        text: c.to_string(),
        expands: false,
        separator: true,
    }
}

/// Ends the word being read: kept, or dropped when it is an output redirection's target.
fn finish(words: &mut Vec<Word>, word: &mut Option<Word>, target: &mut bool) {
    if let Some(word) = word.take()
        && !std::mem::take(target)
    {
        words.push(word);
    }
}

/// Bash words with plain quoting; `None` for an unterminated quote. An unquoted output
/// redirection (`>`, `>>`, `>|`, `2>`, `&>`, `2>&1`) and its target are no words of the
/// command: they name where its output goes, not what it reads.
pub(super) fn words(command: &str) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut quote: Option<char> = None;
    let mut target = false;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(close), c) if c == close => quote = None,
            // Inside double quotes Bash keeps a backslash unless it escapes one of these.
            (Some('"'), '\\') => {
                let word = open(&mut word);
                match chars.next() {
                    Some('\n') => {}
                    Some(next @ ('$' | '`' | '"' | '\\')) => word.text.push(next),
                    next => {
                        word.text.push('\\');
                        word.text.extend(next);
                    }
                }
            }
            (Some('"'), '$' | '`') => {
                let word = open(&mut word);
                word.expands |= c == '`' || expansion(chars.peek());
                word.text.push(c);
            }
            (Some(_), c) => open(&mut word).text.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                open(&mut word);
            }
            (None, '\\') => {
                let word = open(&mut word);
                word.expands |= chars.peek().is_some_and(|next| next.is_alphanumeric());
                word.text.extend(chars.next());
            }
            (None, c) if c.is_whitespace() => finish(&mut words, &mut word, &mut target),
            (None, '>' | '&') if c == '>' || chars.peek() == Some(&'>') => {
                // A file descriptor written right before `>` belongs to the redirection.
                if c == '>'
                    && word.as_ref().is_some_and(|w| {
                        !w.text.is_empty() && w.text.chars().all(|d| d.is_ascii_digit())
                    })
                {
                    word = None;
                }
                finish(&mut words, &mut word, &mut target);
                while chars.next_if(|&next| next == '>' || next == '|').is_some() {}
                // `>&1` or `>&-` copies or closes a descriptor and names no file.
                if c == '>' && chars.next_if_eq(&'&').is_some() {
                    while chars
                        .next_if(|next| next.is_ascii_digit() || *next == '-')
                        .is_some()
                    {}
                } else {
                    target = true;
                }
            }
            (None, '|' | ';' | '&' | '(' | ')') => {
                finish(&mut words, &mut word, &mut target);
                target = false;
                words.push(separator(c));
            }
            (None, c) => {
                let fresh = word.is_none();
                let peek = chars.peek();
                let word = open(&mut word);
                word.expands |= c == '$' && expansion(peek) || c == '`' || c == '~' && fresh;
                word.text.push(c);
            }
        }
    }
    finish(&mut words, &mut word, &mut target);
    quote.is_none().then_some(words)
}

/// Whether a `$` before `next` expands: before a name, a digit, `{`, `(` or a special
/// parameter. A `$` at the end or before a space or quote stays a `$`.
fn expansion(next: Option<&char>) -> bool {
    next.is_some_and(|&next| next.is_alphanumeric() || next == '_' || "{(@*#?$!-".contains(next))
}

/// PowerShell words: a single-quoted string is literal (`''` is a quote), a backquote escapes
/// the next character, and `$` outside single quotes expands. `None` for an unterminated quote.
fn powershell_words(command: &str) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(close), c) if c == close => {
                if chars.peek() == Some(&close) {
                    chars.next();
                    open(&mut word).text.push(close);
                } else {
                    quote = None;
                }
            }
            (Some('"'), '`') => open(&mut word).text.extend(chars.next()),
            (Some('"'), '$') => {
                let peek = chars.peek();
                let word = open(&mut word);
                word.expands |= expansion(peek);
                word.text.push(c);
            }
            (Some(_), c) => open(&mut word).text.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                open(&mut word);
            }
            (None, '`') => open(&mut word).text.extend(chars.next()),
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, '|' | ';' | '&' | '(' | ')') => {
                words.extend(word.take());
                words.push(separator(c));
            }
            (None, c) => {
                let fresh = word.is_none();
                let peek = chars.peek();
                let word = open(&mut word);
                word.expands |= c == '$' && expansion(peek) || c == '~' && fresh;
                word.text.push(c);
            }
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// Command segments, each with whether a single `|` feeds it another command's output and
/// where it starts. A group's `{` and `}` are no command of their own.
fn segments(words: &[Word]) -> Vec<(bool, usize, &[Word])> {
    let mut segments = Vec::new();
    let mut start = 0;
    for end in (0..=words.len()).filter(|&i| i == words.len() || words[i].separator) {
        let piped = start >= 1
            && words[start - 1].text == "|"
            && (start < 2 || !(words[start - 2].separator && words[start - 2].text == "|"));
        let mut from = start;
        while from < end && words[from].is("{") {
            from += 1;
        }
        let mut to = end;
        while to > from && words[to - 1].is("}") {
            to -= 1;
        }
        if to > from {
            segments.push((piped, from, &words[from..to]));
        }
        start = end + 1;
    }
    segments
}

/// Programs that search file contents. Only `rg`, `grep` and `git grep` spelled bare are read;
/// the others, and a program path, are recognized searches of a form Craft does not read.
const SEARCHERS: &[&str] = &["rg", "grep", "egrep", "fgrep"];

/// Shells whose `-c` script is a command line of its own.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash"];

/// PowerShell, whose `-Command` script is a PowerShell command line of its own.
const POWERSHELLS: &[&str] = &["pwsh", "powershell", "pwsh.exe", "powershell.exe"];

/// How deep shells may run shells before Craft stops reading.
const DEPTH: usize = 4;

fn base(word: &str) -> &str {
    word.rsplit(['/', '\\']).next().unwrap_or(word)
}

/// PowerShell's `Select-String` and its alias.
fn select_string(word: &str) -> bool {
    word.eq_ignore_ascii_case("select-string") || word.eq_ignore_ascii_case("sls")
}

/// The one search of a command line a lookup could answer, or the [`Search`] it is instead:
/// read as PowerShell when the host's tool runs `powershell`, otherwise as Bash.
pub(super) fn read(command: &str, powershell: bool) -> Result<Read, Search> {
    read_line(command, powershell, false, 0)
}

/// Every search segment of a command line, each read on its own as [`read`] reads the one: for
/// telling apart what a line that runs several searches looks for. Bash only.
pub(super) fn read_each(command: &str) -> Vec<Result<Read, Search>> {
    let Some(words) = words(command) else {
        return Vec::new();
    };
    segments(&words)
        .iter()
        .filter_map(|(piped, _, segment)| segment_read(segment, *piped, false, 0))
        .collect()
}

/// `command` read as Bash or as PowerShell; `fed` when another command's output feeds it.
fn read_line(command: &str, powershell: bool, fed: bool, depth: usize) -> Result<Read, Search> {
    let read = if powershell {
        powershell_words(command)
    } else {
        words(command)
    };
    let Some(words) = read else {
        // An unterminated quote: a search Craft cannot read when a word names a searcher.
        let named = command
            .split(|c: char| c.is_whitespace() || "|;&'\"".contains(c))
            .any(|word| SEARCHERS.contains(&base(word)) || select_string(word));
        return Err(if named {
            Search::Skipped("unsupported-form")
        } else {
            Search::None
        });
    };
    let segments = segments(&words);
    // A command line that runs Select-String is PowerShell's: its quoting is not Bash's.
    if !powershell
        && segments
            .iter()
            .any(|(_, _, segment)| segment.first().is_some_and(|w| select_string(&w.text)))
    {
        return read_line(command, true, fed, depth);
    }
    let mut found = None;
    for (at, (piped, _, segment)) in segments.iter().enumerate() {
        let piped = *piped || fed && at == 0;
        let Some(read) = segment_read(segment, piped, powershell, depth) else {
            continue;
        };
        if found.is_some() {
            return Err(Search::Skipped("unsupported-form"));
        }
        found = Some((at, read));
    }
    let Some((at, read)) = found else {
        return Err(Search::None);
    };
    let read = read?;
    Ok(read.within(folder_at(&words, &segments, at).as_deref()))
}

/// The folder the segment at `at` runs in, relative to where the line started; `None` when
/// Craft cannot tell. A `cd` in a subshell that has closed, or one the search runs after only
/// when it failed (`cd x || rg …`), leaves it unknown.
fn folder_at(words: &[Word], segments: &[(bool, usize, &[Word])], at: usize) -> Option<String> {
    let before = &words[..segments[at].1];
    let undone = before.windows(2).any(|pair| {
        pair[0].separator && pair[1].separator && pair[0].text == "|" && pair[1].text == "|"
    }) || before.iter().any(|word| word.separator && word.text == ")");
    let earlier: Vec<&[Word]> = segments[..at]
        .iter()
        .map(|(_, _, segment)| *segment)
        .collect();
    directory(&earlier).filter(|_| !undone || earlier.iter().all(|s| !changes_directory(s)))
}

/// Every search of a Bash command line that reads the project, each as [`read`] reads a line's
/// one search, with where it runs. A filter of another command's output reads no project and
/// is left out; `None` when a search in it is of a form Craft does not read.
pub(super) fn read_all(command: &str) -> Option<Vec<Read>> {
    let words = words(command)?;
    let segments = segments(&words);
    if segments
        .iter()
        .any(|(_, _, segment)| segment.first().is_some_and(|w| select_string(&w.text)))
    {
        return None;
    }
    let mut reads = Vec::new();
    for (at, (piped, _, segment)) in segments.iter().enumerate() {
        match segment_read(segment, *piped, false, 0) {
            None | Some(Err(Search::Skipped("not-code"))) => {}
            Some(Ok(read)) => reads.push(read.within(folder_at(&words, &segments, at).as_deref())),
            Some(Err(_)) => return None,
        }
    }
    Some(reads)
}

/// Whether a segment is a `cd` or one of its PowerShell spellings.
fn changes_directory(segment: &[Word]) -> bool {
    segment.first().is_some_and(|first| {
        [
            "cd",
            "pushd",
            "popd",
            "chdir",
            "sl",
            "set-location",
            "push-location",
            "pop-location",
        ]
        .iter()
        .any(|cd| first.text.eq_ignore_ascii_case(cd))
    })
}

/// The folder the `cd`s of `earlier` segments move the shell to, relative to where it
/// started; `None` for a `cd` with no folder, to `-`, or to a path the shell expands.
fn directory(earlier: &[&[Word]]) -> Option<String> {
    let mut directory = Some(String::new());
    for segment in earlier {
        if !changes_directory(segment) {
            continue;
        }
        let folder = match &segment[1..] {
            [folder] => Some(folder),
            [option, folder]
                if option.text.eq_ignore_ascii_case("-path")
                    || option.text.eq_ignore_ascii_case("-literalpath") =>
            {
                Some(folder)
            }
            _ => None,
        };
        directory = match folder {
            Some(folder) if !folder.expands && folder.text != "-" => {
                directory.map(|directory| joined(&directory, &folder.text))
            }
            _ => None,
        };
    }
    directory
}

/// What a wrapper does with the words after it.
enum Wrapper {
    /// Runs the command that starts `skip` words on, in each folder it moves to in turn, with
    /// whether the shell rewrites that folder.
    Runs {
        skip: usize,
        folders: Vec<(String, bool)>,
    },
    /// Runs a command in a way Craft does not read.
    Unread,
    /// Runs no command, such as `command -v rg`.
    NoCommand,
}

/// The options of a wrapper Craft reads: short flags alone, short options with a value (in
/// the same word or the next), the option that moves to a folder, long options, the options
/// that run no command, and how many words follow the options before the command.
struct Grammar {
    flags: &'static str,
    valued: &'static str,
    chdir: Option<(char, &'static str)>,
    long_flags: &'static [&'static str],
    long_valued: &'static [&'static str],
    no_command: &'static str,
    operands: usize,
}

const NONE: Grammar = Grammar {
    flags: "",
    valued: "",
    chdir: None,
    long_flags: &[],
    long_valued: &[],
    no_command: "",
    operands: 0,
};

/// Wrappers that run the command after them, with the options Craft reads. A wrapper's other
/// options, `env -i` (no `PATH`), `sudo -s` or `command -p` (another lookup of the program)
/// among them, leave the command unread.
const GRAMMARS: &[(&str, Grammar)] = &[
    (
        "sudo",
        Grammar {
            flags: "AbEHknPS",
            valued: "ugpCrtTUh",
            chdir: Some(('D', "--chdir")),
            long_flags: &[
                "--askpass",
                "--background",
                "--preserve-env",
                "--set-home",
                "--non-interactive",
                "--reset-timestamp",
                "--stdin",
            ],
            long_valued: &[
                "--user",
                "--group",
                "--prompt",
                "--close-from",
                "--role",
                "--type",
                "--command-timeout",
                "--other-user",
                "--host",
            ],
            no_command: "lvVeK",
            ..NONE
        },
    ),
    (
        "doas",
        Grammar {
            flags: "n",
            valued: "u",
            ..NONE
        },
    ),
    (
        "env",
        Grammar {
            flags: "0v",
            valued: "u",
            chdir: Some(('C', "--chdir")),
            long_flags: &["--null", "--debug"],
            long_valued: &["--unset"],
            ..NONE
        },
    ),
    (
        "time",
        Grammar {
            flags: "pvaq",
            valued: "fo",
            long_flags: &["--portability", "--verbose", "--append", "--quiet"],
            long_valued: &["--format", "--output"],
            ..NONE
        },
    ),
    (
        "nice",
        Grammar {
            valued: "n",
            long_valued: &["--adjustment"],
            ..NONE
        },
    ),
    ("nohup", NONE),
    (
        "timeout",
        Grammar {
            flags: "v",
            valued: "sk",
            long_flags: &["--preserve-status", "--foreground", "--verbose"],
            long_valued: &["--signal", "--kill-after"],
            operands: 1,
            ..NONE
        },
    ),
    (
        "command",
        Grammar {
            no_command: "vV",
            ..NONE
        },
    ),
    (
        "exec",
        Grammar {
            flags: "cl",
            valued: "a",
            ..NONE
        },
    ),
];

/// Commands that run a command Craft cannot tell: a package runner may pick another
/// executable, and `xargs` takes its arguments from its input.
const UNREAD_WRAPPERS: &[&str] = &["npx", "xargs"];

/// Environment a search program reads to choose its program, options or repository.
fn changes_search(variable: &str) -> bool {
    matches!(variable, "PATH" | "GREP_OPTIONS" | "RIPGREP_CONFIG_PATH")
        || variable.starts_with("GIT_")
}

/// What `name` does with the words after it, or `None` when it is no wrapper.
fn wrapper(name: &str, rest: &[Word]) -> Option<Wrapper> {
    if UNREAD_WRAPPERS.contains(&name) {
        return Some(Wrapper::Unread);
    }
    let (_, grammar) = GRAMMARS.iter().find(|(wrapper, _)| *wrapper == name)?;
    let mut folders = Vec::new();
    let mut at = 0;
    while let Some(word) = rest.get(at) {
        at += 1;
        let text = word.text.as_str();
        if text == "--" {
            break;
        }
        // An option's value: the rest of its word, or the next word.
        let mut value = |inline: Option<&str>| match inline {
            Some(inline) => Some((inline.to_string(), word.expands)),
            None => {
                at += 1;
                rest.get(at - 1)
                    .map(|next| (next.text.clone(), next.expands))
            }
        };
        if text.starts_with("--") {
            let (option, inline) = match text.split_once('=') {
                Some((option, inline)) => (option, Some(inline)),
                None => (text, None),
            };
            if grammar.chdir.is_some_and(|(_, chdir)| chdir == option) {
                folders.push(value(inline)?);
            } else if grammar.long_valued.contains(&option) {
                value(inline)?;
            } else if !grammar.long_flags.contains(&option)
                || inline.is_some() && option != "--preserve-env"
            {
                return Some(Wrapper::Unread);
            }
            continue;
        }
        let Some(cluster) = text.strip_prefix('-').filter(|c| !c.is_empty()) else {
            at -= 1;
            break;
        };
        // `nice -10`: an adjustment written as the option.
        if name == "nice" && cluster.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        for (i, flag) in cluster.char_indices() {
            if grammar.no_command.contains(flag) {
                return Some(Wrapper::NoCommand);
            }
            let chdir = grammar.chdir.is_some_and(|(chdir, _)| chdir == flag);
            if grammar.valued.contains(flag) || chdir {
                let rest = &cluster[i + flag.len_utf8()..];
                let given = value((!rest.is_empty()).then_some(rest))?;
                if chdir {
                    folders.push(given);
                }
                break;
            }
            if !grammar.flags.contains(flag) {
                return Some(Wrapper::Unread);
            }
        }
    }
    let skip = at + grammar.operands;
    (skip <= rest.len()).then_some(Wrapper::Runs { skip, folders })
}

/// A search of a form Craft does not read.
fn unread() -> Result<Read, Search> {
    Err(Search::Skipped("unsupported-form"))
}

/// The search one command segment runs, read through its wrappers: `None` for no search.
fn segment_read(
    segment: &[Word],
    piped: bool,
    powershell: bool,
    depth: usize,
) -> Option<Result<Read, Search>> {
    let mut folder = Some(String::new());
    let mut words = segment;
    loop {
        let [first, rest @ ..] = words else {
            return None;
        };
        let name = first.text.as_str();
        // `NAME=value` before a command sets its environment.
        if let Some((variable, _)) = name.split_once('=').filter(|_| !powershell)
            && !variable.is_empty()
            && variable
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            if changes_search(variable) {
                return names_search(rest, powershell, depth).then(unread);
            }
            words = rest;
            continue;
        }
        // A program the shell spells at run time is no search Craft can name.
        if first.expands {
            return None;
        }
        if name == "rg" || name == "grep" {
            let listing = rest.iter().any(|w| w.is("--files") || w.is("--type-list"));
            if name == "rg" && listing {
                return None;
            }
            return Some(arguments(name, rest, piped).map(|read| read.within(folder.as_deref())));
        }
        if SEARCHERS.contains(&base(name)) {
            let listing = rest.iter().any(|w| w.is("--files") || w.is("--type-list"));
            return (!listing || base(name) != "rg").then(unread);
        }
        if base(name) == "git" {
            return git(name, rest, piped, folder);
        }
        if powershell && select_string(name) {
            return Some(
                select_string_read(rest, piped).map(|read| read.within(folder.as_deref())),
            );
        }
        if SHELLS.contains(&base(name)) {
            return script(rest, false, piped, depth, folder);
        }
        if POWERSHELLS
            .iter()
            .any(|shell| base(name).eq_ignore_ascii_case(shell))
        {
            return script(rest, true, piped, depth, folder);
        }
        match wrapper(base(name), rest)? {
            Wrapper::NoCommand => return None,
            Wrapper::Unread => return names_search(rest, powershell, depth).then(unread),
            Wrapper::Runs { skip, folders } => {
                for (moved, expands) in folders {
                    folder = folder.filter(|_| !expands).map(|f| joined(&f, &moved));
                }
                words = &rest[skip..];
            }
        }
    }
}

/// Whether some word of `words` starts a search, for a command Craft does not read.
fn names_search(words: &[Word], powershell: bool, depth: usize) -> bool {
    words.iter().enumerate().any(|(at, word)| {
        // `env -S 'rg name'` runs the words of one.
        let name = base(word.text.split_whitespace().next().unwrap_or_default());
        SEARCHERS.contains(&name)
            || powershell && select_string(name)
            || name == "git" && words[at + 1..].iter().any(|w| w.is("grep"))
            || (SHELLS.contains(&name) || POWERSHELLS.iter().any(|s| name.eq_ignore_ascii_case(s)))
                && script(
                    &words[at + 1..],
                    !SHELLS.contains(&name),
                    false,
                    depth,
                    Some(String::new()),
                )
                .is_some()
    })
}

/// `git grep` after Git's own options: `-C` moves to a folder, and a few others change
/// nothing a search finds. An option that picks another repository or changes how grep reads
/// a pattern leaves it unread; another subcommand is no search.
fn git(
    name: &str,
    rest: &[Word],
    piped: bool,
    mut folder: Option<String>,
) -> Option<Result<Read, Search>> {
    let unsupported = Some(Err(Search::Skipped("unsupported-form")));
    let grep = rest.iter().position(|w| w.is("grep"));
    let mut at = 0;
    while let Some(word) = rest.get(at) {
        match word.text.as_str() {
            "grep" => break,
            "-C" => {
                let moved = rest.get(at + 1)?;
                folder = folder
                    .filter(|_| !moved.expands)
                    .map(|f| joined(&f, &moved.text));
                at += 2;
            }
            "-c" => {
                let setting = &rest.get(at + 1)?.text;
                if setting.to_ascii_lowercase().starts_with("grep.") {
                    return grep.and(unsupported);
                }
                at += 2;
            }
            "--no-pager"
            | "-P"
            | "--paginate"
            | "-p"
            | "--no-optional-locks"
            | "--no-replace-objects" => at += 1,
            option if option.starts_with('-') => return grep.and(unsupported),
            // Another subcommand, such as `git log --grep`.
            _ => return None,
        }
    }
    grep?;
    if name != "git" {
        return unsupported;
    }
    Some(arguments("git", &rest[at + 1..], piped).map(|read| read.within(folder.as_deref())))
}

/// The search a shell's `-c` script, or PowerShell's `-Command`, runs: read as a command line
/// of its own, from the folder the shell starts in.
fn script(
    rest: &[Word],
    powershell: bool,
    piped: bool,
    depth: usize,
    folder: Option<String>,
) -> Option<Result<Read, Search>> {
    let unsupported = Some(Err(Search::Skipped("unsupported-form")));
    let mut folder = folder;
    let mut at = 0;
    let text = loop {
        let word = rest.get(at)?;
        at += 1;
        let option = word.text.to_ascii_lowercase();
        if powershell {
            match option.as_str() {
                "-command" | "-c" | "-co" | "-com" | "-comm" | "-comma" | "-comman" => {
                    // PowerShell joins the words after `-Command`; a word that held spaces
                    // inside quotes can no longer be told apart from two.
                    let script = &rest[at..];
                    if script.len() > 1
                        && script.iter().any(|w| w.text.contains(char::is_whitespace))
                    {
                        return Some(unread());
                    }
                    let script: Vec<&str> = script.iter().map(|w| w.text.as_str()).collect();
                    break script.join(" ");
                }
                "-workingdirectory" | "-wd" => {
                    let moved = rest.get(at)?;
                    folder = folder
                        .filter(|_| !moved.expands)
                        .map(|f| joined(&f, &moved.text));
                    at += 1;
                }
                "-executionpolicy" | "-ep" | "-ex" | "-windowstyle" | "-w" | "-outputformat"
                | "-o" | "-inputformat" | "-if" | "-settingsfile" | "-configurationname" => at += 1,
                // A script file, an encoded command or anything else names no command line.
                "-file" | "-f" | "-encodedcommand" | "-e" | "-ec" => return None,
                flag if flag.starts_with('-') => {}
                _ => return None,
            }
        } else {
            match option.as_str() {
                "-o" | "+o" => at += 1,
                flag if flag.starts_with("--") => {}
                flag if flag.starts_with(['-', '+']) && flag.contains('c') => {
                    break rest.get(at)?.text.clone();
                }
                flag if flag.starts_with(['-', '+']) => {}
                // A script file.
                _ => return None,
            }
        }
    };
    if depth >= DEPTH {
        return unsupported;
    }
    match read_line(&text, powershell, piped, depth + 1) {
        Err(Search::None) => None,
        Err(search) => Some(Err(search)),
        Ok(read) => Some(Ok(read.within(folder.as_deref()))),
    }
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
    "-d",
    "-E",
    "--max-depth",
    "--max-filesize",
    "--encoding",
    "--sortr",
    "--pre",
    "--pre-glob",
    "--type-add",
    "--type-clear",
    "--ignore-file",
    "--path-separator",
    "--context-separator",
    "--field-context-separator",
    "--field-match-separator",
    "--engine",
    "--dfa-size-limit",
    "--regex-size-limit",
    "--hostname-bin",
    "--hyperlink-format",
    "--max-columns-preview",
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
    "--include",
    "--exclude",
    "--exclude-dir",
    "--exclude-from",
    "--label",
    "--binary-files",
    "--devices",
    "--directories",
    "--threads",
    "--open-files-in-pager",
];

/// The pattern and places of `rg`, `grep` or `git grep` (`program`) with `arguments`.
fn arguments(program: &str, arguments: &[Word], piped: bool) -> Result<Read, Search> {
    let unsupported = || Err(Search::Skipped("unsupported-form"));
    let valued = if program == "rg" {
        RG_VALUED
    } else {
        GREP_VALUED
    };
    // `git grep` reads the repository, never another command's output.
    let piped = piped && program != "git";
    let mut patterns = Vec::new();
    let mut positional = Vec::new();
    let mut literal = false;
    let mut rest = arguments.iter();
    let mut options = true;
    while let Some(word) = rest.next() {
        match word.text.as_str() {
            "--" if options => options = false,
            "-e" | "--regexp" if options => match rest.next() {
                Some(pattern) => patterns.push(pattern),
                None => return unsupported(),
            },
            "-v" | "--invert-match" | "-f" | "--file" if options => return unsupported(),
            "-F" | "--fixed-strings" if options => literal = true,
            flag if options && valued.contains(&flag) => {
                if rest.next().is_none() {
                    return unsupported();
                }
            }
            flag if options && flag.starts_with('-') && flag.len() > 1 => {
                if flag.starts_with("--") {
                    continue;
                }
                // Combined short flags, up to one that takes a value: the rest of the word, or
                // the next one. An inverted match or a pattern file names nothing.
                for (at, letter) in flag[1..].char_indices() {
                    if matches!(letter, 'v' | 'f' | 'e') {
                        return unsupported();
                    }
                    literal |= letter == 'F';
                    if valued.contains(&format!("-{letter}").as_str()) {
                        if at + letter.len_utf8() == flag.len() - 1 && rest.next().is_none() {
                            return unsupported();
                        }
                        break;
                    }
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
    // A pattern the shell builds at run time names nothing Craft can read.
    if pattern.expands {
        return unsupported();
    }
    // A piped search without a file operand reads the other command's output, not the
    // repository.
    if piped && operands.is_empty() {
        return Err(Search::Skipped("not-code"));
    }
    Ok(Read {
        pattern: pattern.text.clone(),
        literal,
        places: places(operands.iter().copied()),
    })
}

/// The places a search names, or its own folder when it names none; `None` when the shell
/// rewrites one of them.
fn places<'a>(operands: impl Iterator<Item = &'a Word>) -> Option<Vec<String>> {
    let places: Option<Vec<String>> = operands
        .map(|operand| (!operand.expands).then(|| operand.text.clone()))
        .collect();
    places.map(|places| {
        if places.is_empty() {
            vec![".".into()]
        } else {
            places
        }
    })
}

/// Select-String's parameters: whether each takes a value, and what it does to a search.
const SELECT_STRING: &[(&str, Parameter)] = &[
    ("pattern", Parameter::Pattern),
    ("path", Parameter::Path),
    ("literalpath", Parameter::Path),
    ("pspath", Parameter::Path),
    ("lp", Parameter::Path),
    ("simplematch", Parameter::Literal),
    ("casesensitive", Parameter::Switch),
    ("allmatches", Parameter::Switch),
    ("list", Parameter::Switch),
    ("quiet", Parameter::Switch),
    ("raw", Parameter::Switch),
    ("noemphasis", Parameter::Switch),
    ("verbose", Parameter::Switch),
    ("vb", Parameter::Switch),
    ("debug", Parameter::Switch),
    ("db", Parameter::Switch),
    ("include", Parameter::Value),
    ("exclude", Parameter::Value),
    ("context", Parameter::Value),
    ("encoding", Parameter::Value),
    ("culture", Parameter::Value),
    ("erroraction", Parameter::Value),
    ("ea", Parameter::Value),
    ("warningaction", Parameter::Value),
    ("wa", Parameter::Value),
    ("informationaction", Parameter::Value),
    ("infa", Parameter::Value),
    ("errorvariable", Parameter::Value),
    ("ev", Parameter::Value),
    ("warningvariable", Parameter::Value),
    ("wv", Parameter::Value),
    ("informationvariable", Parameter::Value),
    ("iv", Parameter::Value),
    ("outvariable", Parameter::Value),
    ("ov", Parameter::Value),
    ("outbuffer", Parameter::Value),
    ("ob", Parameter::Value),
    ("pipelinevariable", Parameter::Value),
    ("pv", Parameter::Value),
    ("notmatch", Parameter::Unread),
    ("inputobject", Parameter::Unread),
];

#[derive(Clone, Copy, PartialEq)]
enum Parameter {
    Pattern,
    Path,
    Literal,
    Switch,
    Value,
    Unread,
}

/// A Select-String parameter as PowerShell binds it: its full name or alias, or a prefix only
/// one of them starts with.
fn parameter(name: &str) -> Option<Parameter> {
    let name = name.to_ascii_lowercase();
    if let Some((_, exact)) = SELECT_STRING.iter().find(|(known, _)| *known == name) {
        return Some(*exact);
    }
    let mut matching = SELECT_STRING
        .iter()
        .filter(|(known, _)| known.starts_with(&name));
    match (matching.next(), matching.next()) {
        (Some((_, only)), None) => Some(*only),
        _ => None,
    }
}

/// The pattern and places of `Select-String` with `arguments`: by default a regular expression,
/// with `-SimpleMatch` a literal string. Without `-Path` it reads its input, not the project.
fn select_string_read(arguments: &[Word], piped: bool) -> Result<Read, Search> {
    let unsupported = || Err(Search::Skipped("unsupported-form"));
    // Each value as its text and whether the shell rewrites it.
    let mut pattern: Option<(String, bool)> = None;
    let mut paths: Vec<(String, bool)> = Vec::new();
    let mut literal = false;
    let mut positional = 0;
    let mut rest = arguments.iter();
    while let Some(word) = rest.next() {
        let named = word
            .text
            .strip_prefix('-')
            .filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()));
        let Some(named) = named else {
            let value = (word.text.clone(), word.expands);
            match positional {
                0 => pattern = Some(value),
                1 => paths.push(value),
                _ => return unsupported(),
            }
            positional += 1;
            continue;
        };
        // `-Name:value` binds the value in the same word.
        let (name, inline) = match named.split_once(':') {
            Some((name, value)) => (name, Some((value.to_string(), word.expands))),
            None => (named, None),
        };
        let Some(kind) = parameter(name) else {
            return unsupported();
        };
        if kind == Parameter::Literal {
            literal = inline.is_none_or(|(value, _)| value.eq_ignore_ascii_case("$true"));
            continue;
        }
        if kind == Parameter::Switch {
            continue;
        }
        let value = match inline {
            Some(value) => value,
            None => match rest.next() {
                Some(word) => (word.text.clone(), word.expands),
                None => return unsupported(),
            },
        };
        match kind {
            Parameter::Pattern => pattern = Some(value),
            Parameter::Path => paths.push(value),
            Parameter::Value => {}
            _ => return unsupported(),
        }
    }
    let Some((pattern, dynamic)) = pattern else {
        return unsupported();
    };
    // Several patterns (`a,b`) or one built at run time name nothing Craft can read.
    if dynamic || pattern.contains(',') {
        return unsupported();
    }
    if paths.is_empty() {
        return Err(if piped {
            Search::Skipped("not-code")
        } else {
            Search::Skipped("unsupported-form")
        });
    }
    // `-Path a,b` names two places.
    let places = paths
        .iter()
        .map(|(path, expands)| {
            (!expands).then(|| {
                path.split(',')
                    .filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
        })
        .collect::<Option<Vec<_>>>()
        .map(|places| places.concat());
    Ok(Read {
        pattern,
        literal,
        places,
    })
}

/// `path` read from `directory` (empty for the shell's own); an absolute path stands alone.
fn joined(directory: &str, path: &str) -> String {
    let absolute = path.starts_with(['/', '\\']) || path.get(1..2) == Some(":");
    if directory.is_empty() || absolute {
        path.to_string()
    } else if path == "." {
        directory.to_string()
    } else {
        format!("{}/{path}", directory.trim_end_matches(['/', '\\']))
    }
}
